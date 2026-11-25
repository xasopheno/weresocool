//! No host off macOS: a `Plugin` stage is silent there.
use std::sync::{Arc, Mutex};

pub struct Unit;

impl Unit {
    pub fn midi(&mut self, _status: u8, _d1: u8, _d2: u8, _offset: u32) {}
    pub fn params(&self) -> Vec<super::ParamInfo> {
        Vec::new()
    }
    pub fn set_param(&mut self, _id: u32, _value: f32) {}
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        l.fill(0.0);
        r.fill(0.0);
    }
}

pub fn open(_name: &str, _state: Option<&str>, _rate: f64) -> Option<Arc<Mutex<Unit>>> {
    None
}

pub fn list() -> Vec<(String, bool)> {
    Vec::new()
}

pub fn edit(_name: &str, _path: &std::path::Path) -> Result<(), String> {
    Err("plugins are hosted on macOS only".into())
}

pub fn params(_name: &str, _state: Option<&std::path::Path>) -> Result<Vec<super::ParamInfo>, String> {
    Err("plugins are hosted on macOS only".into())
}

pub fn rack() -> Vec<super::RackEntry> {
    Vec::new()
}

pub fn show_window(_id: u64) {}

pub fn touched() -> Vec<super::Touch> {
    Vec::new()
}

pub fn forget_touch(_id: u64, _key: &str) {}

pub fn forget_touches() {}

pub fn learn(_id: u64, _on: bool) {}

pub fn driven(_name: &str, _state: Option<&str>, _rate: f64, _ids: &[u32]) {}

pub fn range_of(_name: &str, _state: Option<&str>, _key: &str) -> Option<(f64, f64)> {
    None
}

pub fn tend_windows() {}
