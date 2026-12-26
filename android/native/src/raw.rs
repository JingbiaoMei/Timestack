//! Raw brackets use the same progress and result events as JPEG stacks. Decode one at
//! a time so the raw file and the two copies needed for resampling fit on a phone.

use super::*;
use timestack_core::raw_hdr::RawHdr;

pub(super) struct Bracket {
    pub hdr: RawHdr,
    pub linear: bool,
}

impl Bracket {
    pub fn info(&self) -> serde_json::Value {
        let (width, height) = self.hdr.size().unwrap_or((0, 0));
        json!({
            "mode": "hdr", "frames": self.hdr.fitted().len(), "width": width, "height": height,
            "batch": 1, "blurred": self.hdr.blurred(), "orientation": self.hdr.orientation(),
        })
    }

    pub fn add(&mut self, files: Vec<Result<Vec<u8>, String>>) -> String {
        let errors: Vec<_> = files.into_iter().map(|f| f.and_then(|b| self.hdr.add(&b)).err()).collect();
        let mut info = self.info();
        info["errors"] = json!(errors);
        info.to_string()
    }
}
