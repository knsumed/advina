//! Save every wallpaper side by side: `cargo run -p advina-wallpaper --example sheet out.png`
fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "wallpapers.png".into());
    let list = advina_wallpaper::list();
    let (w, h) = (320u32, 200u32);
    let mut sheet = image::RgbaImage::new(w * 3, h * list.len().div_ceil(3) as u32);
    for (i, wp) in list.iter().enumerate() {
        let p = advina_wallpaper::render(wp, w, h).expect("render");
        let img = image::RgbaImage::from_raw(p.width, p.height, p.rgba).unwrap();
        image::imageops::overlay(&mut sheet, &img, (i as u32 % 3 * w) as i64, (i as u32 / 3 * h) as i64);
    }
    sheet.save(&out).expect("save");
}
