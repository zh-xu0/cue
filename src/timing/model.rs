//! The speech models, and where they come from.
use crate::download::{download, Download};
use crate::tools;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Model {
    /// Cohere Transcribe 2.0 nano. The best for English, by a test on a real gaming video.
    Nano,
    /// Whisper, for every other language.
    Base,
    Small,
}

impl Model {
    pub fn file(self) -> &'static str {
        match self {
            Model::Nano => "cohere-transcribe-2.0-nano-Q4_K_M.gguf",
            Model::Base => "ggml-base.bin",
            Model::Small => "ggml-small.bin",
        }
    }
    pub fn megabytes(self) -> u64 {
        self.facts().0.div_ceil(1_000_000)
    }
    /// The helper program that runs this model.
    pub fn program(self) -> &'static str {
        match self {
            Model::Nano => "transcribe-cli",
            Model::Base | Model::Small => "whisper-cli",
        }
    }
    /// Whisper's name for this model's word-timing settings.
    pub(super) fn preset(self) -> Option<&'static str> {
        match self {
            Model::Nano => None,
            Model::Base => Some("base"),
            Model::Small => Some("small"),
        }
    }
    pub fn path(self) -> PathBuf {
        tools::data_dir().join("models").join(self.file())
    }
    /// The exact size and SHA-256 of the file.
    fn facts(self) -> (u64, &'static str) {
        match self {
            Model::Nano => (334_728_224, "96685bb54510d43e6cd7c729d02931a232466721cc4de3cec5d5d4f3438bcf81"),
            Model::Base => (147_951_465, "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe"),
            Model::Small => (487_601_967, "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b"),
        }
    }
    pub fn ready(self) -> bool {
        std::fs::metadata(self.path()).is_ok_and(|m| m.is_file() && m.len() == self.facts().0)
    }
    pub fn fetch(self, cancel: &AtomicBool, progress: impl Fn(Download)) -> Result<(), String> {
        // A fixed version, so everyone gets the file that was tested.
        let version = match self {
            Model::Nano => "handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11",
            Model::Base | Model::Small => "ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1",
        };
        let url = format!("https://huggingface.co/{version}/{}", self.file());
        download("The speech model", &url, &self.path(), self.facts().1, cancel, progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fetches the real 148 MB model: `XDG_DATA_HOME=/some/empty/folder cargo test --lib real_download -- --ignored --nocapture`
    #[test]
    #[ignore = "uses the internet"]
    fn real_download() {
        Model::Base.fetch(&AtomicBool::new(false), |d| println!("{}  {}", d.amount(), d.pace())).unwrap();
        assert!(Model::Base.ready());
    }
}
