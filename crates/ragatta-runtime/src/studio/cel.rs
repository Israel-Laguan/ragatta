//! CelOutline pass: composed on the CPU from three GPU passes (pbr, depth, mask) of the same frame.
//! Pure functions over images, so the look is unit-testable and deterministic without a GPU.

use super::DEPTH_FAR_M;
use image::{ImageBuffer, Luma, Rgb, RgbImage};

pub(super) type Depth16 = ImageBuffer<Luma<u16>, Vec<u16>>;

/// Pixels darker than this (sRGB luma, 0..1) fall in the shade tone.
const SHADE_THRESHOLD: f32 = 0.30;
const SHADE_FACTOR: f32 = 0.6;
/// A depth edge is a curvature spike larger than this fraction of the local distance: slanted floors and walls stay clean.
const DEPTH_EDGE_REL: f32 = 0.06;
const OUTLINE: Rgb<u8> = Rgb([20, 20, 24]);

fn metres(v: u16) -> f32 {
    (1.0 - v as f32 / 65535.0) * DEPTH_FAR_M
}

fn shade(p: Rgb<u8>) -> Rgb<u8> {
    let [r, g, b] = p.0.map(f32::from);
    let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
    if luma < SHADE_THRESHOLD { Rgb(p.0.map(|c| (f32::from(c) * SHADE_FACTOR).round() as u8)) } else { p }
}

/// True where a silhouette (id change) or a depth discontinuity crosses this pixel.
fn is_edge(depth: &Depth16, mask: &RgbImage, x: u32, y: u32) -> bool {
    let (w, h) = depth.dimensions();
    let d = |x: u32, y: u32| metres(depth.get_pixel(x, y)[0]);
    let id_edge = (x + 1 < w && mask.get_pixel(x, y) != mask.get_pixel(x + 1, y)) || (y + 1 < h && mask.get_pixel(x, y) != mask.get_pixel(x, y + 1));
    let c = d(x, y);
    let bends = |a: f32, b: f32| (a + b - 2.0 * c).abs() > DEPTH_EDGE_REL * c;
    let depth_edge = (x > 0 && x + 1 < w && bends(d(x - 1, y), d(x + 1, y))) || (y > 0 && y + 1 < h && bends(d(x, y - 1), d(x, y + 1)));
    id_edge || depth_edge
}

/// Two-tone shading from `pbr` plus an outline from `depth` and `mask`; all three must share one size.
pub(super) fn compose(pbr: &RgbImage, depth: &Depth16, mask: &RgbImage) -> RgbImage {
    let (w, h) = pbr.dimensions();
    assert!(depth.dimensions() == (w, h) && mask.dimensions() == (w, h), "cel inputs must share one size");
    let mut out = RgbImage::from_fn(w, h, |x, y| shade(*pbr.get_pixel(x, y)));
    // Line width follows the resolution: `grow` is a radius, so lines are 1 px below ~750 px, 3 px up to ~1750 px, 5 px beyond.
    let grow = (w.max(h) as f32 / 1000.0 - 0.25).round().max(0.0) as i64;
    let edges: Vec<(u32, u32)> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|&(x, y)| is_edge(depth, mask, x, y)).collect();
    for (x, y) in edges {
        for dy in -grow..=grow {
            for dx in -grow..=grow {
                let (nx, ny) = (i64::from(x) + dx, i64::from(y) + dy);
                if (0..i64::from(w)).contains(&nx) && (0..i64::from(h)).contains(&ny) {
                    out.put_pixel(nx as u32, ny as u32, OUTLINE);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 32;
    const H: u32 = 16;
    const GREY: Rgb<u8> = Rgb([200, 200, 200]);

    fn level(metres: f32) -> u16 {
        ((1.0 - metres / DEPTH_FAR_M) * 65535.0).round() as u16
    }
    fn flat(m: f32) -> Depth16 {
        Depth16::from_pixel(W, H, Luma([level(m)]))
    }
    fn lit() -> RgbImage {
        RgbImage::from_pixel(W, H, GREY)
    }
    fn black() -> RgbImage {
        RgbImage::from_pixel(W, H, Rgb([0, 0, 0]))
    }

    #[test]
    fn depth_step_is_outlined_and_far_pixels_are_not() {
        let d = Depth16::from_fn(W, H, |x, _| Luma([level(if x < 16 { 3.0 } else { 9.0 })]));
        let out = compose(&lit(), &d, &black());
        assert_eq!(*out.get_pixel(15, 8), OUTLINE);
        assert_eq!((*out.get_pixel(2, 8), *out.get_pixel(29, 8)), (GREY, GREY));
    }

    #[test]
    fn a_slanted_surface_has_no_outline() {
        let d = Depth16::from_fn(W, H, |x, _| Luma([level(3.0 + x as f32 * 0.1)]));
        assert_eq!(compose(&lit(), &d, &black()), lit());
    }

    #[test]
    fn id_change_at_equal_depth_is_outlined() {
        let m = RgbImage::from_fn(W, H, |x, _| if x < 16 { Rgb([0, 0, 0]) } else { Rgb([255, 0, 0]) });
        assert_eq!(*compose(&lit(), &flat(5.0), &m).get_pixel(15, 8), OUTLINE);
    }

    #[test]
    fn shade_darkens_only_dark_pixels() {
        assert_eq!(shade(Rgb([100, 50, 50])), Rgb([60, 30, 30]));
        assert_eq!(shade(GREY), GREY);
    }

    #[test]
    fn outline_grows_with_resolution_and_is_clipped_at_the_border() {
        // 1000 px wide: radius 1, so a 3 px line around the step, none further out.
        let (w, h) = (1000, 6);
        let d = Depth16::from_fn(w, h, |x, _| Luma([level(if x < 500 { 3.0 } else { 9.0 })]));
        let out = compose(&RgbImage::from_pixel(w, h, GREY), &d, &RgbImage::from_pixel(w, h, Rgb([0, 0, 0])));
        assert!([498, 499, 500, 501].iter().all(|&x| *out.get_pixel(x, 3) == OUTLINE), "line must be 3+ px wide");
        assert!([495, 496, 503, 504].iter().all(|&x| *out.get_pixel(x, 3) == GREY), "line must not spread further");
        // An edge on the image border is clipped, not a panic or a wrap-around.
        let m = RgbImage::from_fn(w, h, |x, _| if x == 0 { Rgb([255, 0, 0]) } else { Rgb([0, 0, 0]) });
        let out = compose(&RgbImage::from_pixel(w, h, GREY), &Depth16::from_pixel(w, h, Luma([level(5.0)])), &m);
        assert_eq!((*out.get_pixel(0, 0), *out.get_pixel(1, 5), *out.get_pixel(w - 1, 3)), (OUTLINE, OUTLINE, GREY));
    }
}
