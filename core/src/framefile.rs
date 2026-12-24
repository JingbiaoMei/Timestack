//! The file a [`FrameStore`](crate::framestore) keeps its frames in, read and written at any place.
//!
//! On a phone or a computer it is an ordinary file. In a web page there are no files to open: the page
//! itself provides the storage, through the two functions imported below (`web/js/stacker.js`).

use std::path::{Path, PathBuf};

pub(crate) use platform::FrameFile;

#[cfg(not(target_arch = "wasm32"))]
mod platform {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::io::ErrorKind;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub(crate) struct FrameFile {
        path: PathBuf,
        file: File,
    }

    impl FrameFile {
        /// A new file in `dir`.
        pub(crate) fn create(dir: &Path) -> Result<FrameFile, String> {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            loop {
                let path = dir.join(format!("timestack-frames-{}-{}.raw", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
                match OpenOptions::new().read(true).write(true).create_new(true).open(&path) {
                    Ok(file) => return Ok(FrameFile { path, file }),
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(format!("keeping the photos in {}: {e}", dir.display())),
                }
            }
        }

        /// An earlier file, which must hold `length` bytes; anything after them is dropped.
        pub(crate) fn open(path: PathBuf, length: u64) -> Result<FrameFile, String> {
            let file = OpenOptions::new().read(true).write(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let have = file.metadata().map_err(|e| e.to_string())?.len();
            if have < length {
                return Err(format!("{have} bytes of {length}"));
            }
            file.set_len(length).map_err(|e| e.to_string())?;
            Ok(FrameFile { path, file })
        }

        pub(crate) fn path(&self) -> &Path {
            &self.path
        }

        pub(crate) fn write_at(&self, buf: &[u8], offset: u64) -> std::io::Result<()> {
            #[cfg(unix)]
            {
                std::os::unix::fs::FileExt::write_all_at(&self.file, buf, offset)
            }
            #[cfg(windows)]
            {
                let mut done = 0;
                while done < buf.len() {
                    match std::os::windows::fs::FileExt::seek_write(&self.file, &buf[done..], offset + done as u64) {
                        Ok(0) => return Err(ErrorKind::WriteZero.into()),
                        Ok(n) => done += n,
                        Err(e) if e.kind() == ErrorKind::Interrupted => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(())
            }
        }

        /// Fills `buf` without moving a shared position: frames are read on every core at once.
        pub(crate) fn read_at(&self, buf: &mut [u8], offset: u64) -> std::io::Result<()> {
            #[cfg(unix)]
            {
                std::os::unix::fs::FileExt::read_exact_at(&self.file, buf, offset)
            }
            #[cfg(windows)]
            {
                let mut done = 0;
                while done < buf.len() {
                    match std::os::windows::fs::FileExt::seek_read(&self.file, &mut buf[done..], offset + done as u64) {
                        Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                        Ok(n) => done += n,
                        Err(e) if e.kind() == ErrorKind::Interrupted => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(())
            }
        }

        pub(crate) fn sync(&self) -> std::io::Result<()> {
            self.file.sync_data()
        }

        pub(crate) fn remove(&self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod platform {
    use super::*;
    use std::io::{Error, ErrorKind};

    #[link(wasm_import_module = "timestack")]
    unsafe extern "C" {
        /// Keeps `length` bytes from `from` at `offset` of the page's storage; 0 if it could not. An
        /// offset is a float because JavaScript's numbers are: exact up to 2^53.
        fn frames_write(from: *const u8, length: usize, offset: f64) -> u32;
        /// Reads `length` bytes at `offset` into `to`; 0 if it could not.
        fn frames_read(to: *mut u8, length: usize, offset: f64) -> u32;
    }

    /// The page's storage. There is one, so one store at a time.
    pub(crate) struct FrameFile;

    impl FrameFile {
        pub(crate) fn create(_dir: &Path) -> Result<FrameFile, String> {
            Ok(FrameFile)
        }

        pub(crate) fn open(_path: PathBuf, _length: u64) -> Result<FrameFile, String> {
            Err("a web page keeps no checkpoints".into())
        }

        pub(crate) fn path(&self) -> &Path {
            Path::new("")
        }

        pub(crate) fn write_at(&self, buf: &[u8], offset: u64) -> std::io::Result<()> {
            // Safety: the page only reads `buf`, during the call.
            match unsafe { frames_write(buf.as_ptr(), buf.len(), offset as f64) } {
                0 => Err(Error::new(ErrorKind::StorageFull, "the browser's storage is full")),
                _ => Ok(()),
            }
        }

        pub(crate) fn read_at(&self, buf: &mut [u8], offset: u64) -> std::io::Result<()> {
            // Safety: the page only writes `buf`, during the call.
            match unsafe { frames_read(buf.as_mut_ptr(), buf.len(), offset as f64) } {
                0 => Err(Error::other("the browser's storage could not be read")),
                _ => Ok(()),
            }
        }

        pub(crate) fn sync(&self) -> std::io::Result<()> {
            Ok(())
        }

        pub(crate) fn remove(&self) {}
    }
}
