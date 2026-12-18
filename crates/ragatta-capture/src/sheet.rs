//! Contact sheet (CLI `cuts --sheet`, the app's Photo tab) of every cut (start | end) as `contact-sheet.png` + `contact-sheet.html`.
//! The PNG has no text (no font dependency); the HTML carries the labels.

use image::{Rgba, RgbaImage, imageops};
use std::path::Path;

const THUMB_W: u32 = 480;
const GAP: u32 = 8;

/// Bound the combined RGBA sheet to 256 MiB, even for tall, narrow frames.
pub fn check_size(width: u32, height: u32, rows: usize) -> Result<(), String> {
    if !(16..=8192).contains(&width) || !(16..=8192).contains(&height) {
        return Err("anchor dimensions must be in 16..=8192".into());
    }
    let row_height = (height * THUMB_W / width).max(1) + GAP;
    let max_height = (256 * 1024 * 1024) / (4 * (2 * THUMB_W + 3 * GAP));
    if rows > ((max_height - GAP) / row_height) as usize {
        return Err("contact sheet too large, reduce the number of cuts or the frame aspect ratio (height/width)".into());
    }
    Ok(())
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Percent-encode one file name as a relative URL (`./` keeps it from being read as a scheme; `#`, `?` stay literal).
fn url_file(s: &str) -> String {
    let mut out = String::from("./");
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Rows = cuts in order, columns = start, end; images are `<id>-<anchor>-<pass>.png` in `dir`.
pub fn write(dir: &Path, cut_ids: &[String], pass: &str) -> Result<(), String> {
    write_grid(dir, cut_ids, ["start", "end"], pass, "Contact sheet")
}

/// Rows in order, two labelled columns; images are `<row>-<column>-<pass>.png` in `dir`. Writes `contact-sheet.png` and
/// `contact-sheet.html` (titled `title`).
pub fn write_grid(dir: &Path, rows: &[String], columns: [&str; 2], pass: &str, title: &str) -> Result<(), String> {
    let mut thumbs: Vec<[RgbaImage; 2]> = Vec::new();
    for id in rows {
        let load = |anchor: &str| -> Result<RgbaImage, String> {
            let p = dir.join(format!("{id}-{anchor}-{pass}.png"));
            let img = image::open(&p).map_err(|e| format!("{}: {e}", p.display()))?.to_rgba8();
            let h = (img.height() * THUMB_W / img.width().max(1)).max(1);
            Ok(imageops::thumbnail(&img, THUMB_W, h))
        };
        thumbs.push([load(columns[0])?, load(columns[1])?]);
    }
    if thumbs.is_empty() {
        return Err("contact sheet: no rows".into());
    }
    let row_h = thumbs.iter().map(|[a, b]| a.height().max(b.height())).collect::<Vec<_>>();
    let mut sheet = RgbaImage::from_pixel(2 * THUMB_W + 3 * GAP, row_h.iter().sum::<u32>() + (row_h.len() as u32 + 1) * GAP, Rgba([24, 24, 24, 255]));
    let mut y = GAP;
    for ([a, b], h) in thumbs.iter().zip(&row_h) {
        imageops::replace(&mut sheet, a, GAP as i64, y as i64);
        imageops::replace(&mut sheet, b, (2 * GAP + THUMB_W) as i64, y as i64);
        y += h + GAP;
    }
    let png = dir.join("contact-sheet.png");
    sheet.save(&png).map_err(|e| format!("{}: {e}", png.display()))?;

    let mut html = String::from(
        "<!doctype html><meta charset=utf-8><title>TITLE</title>\n<style>body{background:#181818;color:#ddd;font:14px sans-serif}td{padding:4px;vertical-align:top}img{width:480px}</style>\n<table>\n",
    )
    .replace("TITLE", &esc(title));
    for id in rows {
        let e = esc(id);
        html += &format!("<tr><td colspan=2><b>{e}</b></td></tr>\n<tr>");
        for anchor in columns {
            let f = esc(&url_file(&format!("{id}-{anchor}-{pass}.png")));
            html += &format!("<td><a href=\"{f}\"><img src=\"{f}\" alt=\"{e} {anchor}\"></a><br>{anchor}</td>");
        }
        html += "</tr>\n";
    }
    html += "</table>\n";
    let path = dir.join("contact-sheet.html");
    std::fs::write(&path, html).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_png_and_html_with_escaped_ids() {
        let dir = tempfile::tempdir().unwrap();
        for id in ["a&b", "c"] {
            for anchor in ["start", "end"] {
                RgbaImage::from_pixel(960, 540, Rgba([200, 10, 10, 255])).save(dir.path().join(format!("{id}-{anchor}-pbr.png"))).unwrap();
            }
        }
        write(dir.path(), &["a&b".into(), "c".into()], "pbr").unwrap();
        let sheet = image::open(dir.path().join("contact-sheet.png")).unwrap();
        assert_eq!((sheet.width(), sheet.height()), (2 * 480 + 24, 2 * 270 + 3 * 8));
        let html = std::fs::read_to_string(dir.path().join("contact-sheet.html")).unwrap();
        assert!(html.contains("./a%26b-start-pbr.png") && html.contains("<b>a&amp;b</b>") && !html.contains("a&b-"));
        assert_eq!(url_file("javascript:x#?.png"), "./javascript%3Ax%23%3F.png");
    }

    #[test]
    fn missing_render_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(write(dir.path(), &["x".into()], "pbr").is_err());
    }
}
