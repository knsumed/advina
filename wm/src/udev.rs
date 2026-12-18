//! Running on real hardware (from the login screen). Filled in next.
use crate::CalloopData;
use smithay::reexports::calloop::EventLoop;

/// The desktop background colour (brown, like the mockup) until wallpapers exist.
pub const BACKGROUND: [f32; 4] = [0.118, 0.098, 0.086, 1.0];

pub fn init_udev(_: &mut EventLoop<'static, CalloopData>, _: &mut CalloopData) -> Result<(), Box<dyn std::error::Error>> {
    Err("hardware backend not built yet".into())
}
