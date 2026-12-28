//! Simulated inputs and independent core results for the Swift tests.
use std::{env, fs, path::PathBuf};
use timestack_core::{decode, image::Rgb, metadata, output, stack::{Mode, Stacker}, video};

fn main() {
    let dir = PathBuf::from(env::args_os().nth(1).expect("output directory"));
    fs::write(dir.join("colour.icc"), timestack_core::profile::adobe_rgb()).unwrap();
    if env::var("IOS_BENCH").as_deref() == Ok("1") {
        let (width, height) = (3000, 2000);
        let data = (0..width*height*3).map(|j| {
            let (x, y) = (j/3 % width, j/3 / width);
            ((x ^ y) + j%3 * 30) as u8
        }).collect();
        let jpeg = output::encode_jpeg(&Rgb { width, height, data }, 94, None, None).unwrap();
        fs::write(dir.join("large.jpg"), jpeg).unwrap();
    }
    let (width, height) = (531, 517);
    let photos: Vec<_> = (0..4).map(|i| {
        let data = (0..width*height*3).map(|j| {
            let (x, y) = (j/3 % width, j/3 / width);
            if (i*90..i*90+30).contains(&x) && y < 70 { 255 } else { ((x ^ y) % 128 + i * 19 + j%3) as u8 }
        }).collect();
        let jpeg = output::encode_jpeg(&Rgb { width, height, data }, 94, None, None).unwrap();
        fs::write(dir.join(format!("{i}.jpg")), &jpeg).unwrap();
        jpeg
    }).collect();
    for mode in [Mode::Lighten, Mode::Comet { length: 30.0 }, Mode::Mean, Mode::Median, Mode::Darken, Mode::Hdr, Mode::Latest] {
        let mut s = Stacker::new(mode);
        s.set_frame_dir(&dir);
        s.set_line_up(mode.can_line_up());
        let (w,h) = video::video_size(width,height,1080).unwrap();
        let maker = video::FrameMaker::new(width,height,w,h).unwrap();
        let mut video = Vec::new();
        for jpeg in &photos {
            let frame = decode::decode_jpeg(jpeg).unwrap();
            s.add(&frame).unwrap();
            if mode != Mode::Hdr {
                let v = if mode == Mode::Median { maker.frame(&frame) } else { maker.frame(&s) }.unwrap();
                video.extend(v.y);
                for (u,v) in v.u.iter().zip(v.v) {
                    video.extend([*u, v]);
                }
            }
        }
        let path = |ext: &str| dir.join(format!("{}.{ext}", mode.name()));
        fs::write(path("nv12"), video).unwrap();
        let exif = metadata::stack_exif(&photos[0], mode.name(), &format!("Timestack {}", timestack_core::version()));
        let jpeg = output::encode_jpeg(&s.result_u8().unwrap(), 95, None, Some(&exif)).unwrap();
        fs::write(path("rgb"), decode::decode_jpeg(&jpeg).unwrap().data).unwrap();
        fs::write(path("jpg"), jpeg).unwrap();
        output::write_tiff16(&s.result_u16().unwrap(), &path("tif"), 1, None).unwrap();
    }
}
