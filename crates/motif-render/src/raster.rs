//! Turning the scene into pixels: the wallpaper, the blur under translucent
//! windows and the SVG layers.

use resvg::tiny_skia::{
    FillRule, FilterQuality, Paint, Path, PathBuilder, Pattern, Pixmap, SpreadMode, Transform,
};

use crate::geom::Rect;
use crate::scene::Frost;

/// How much the background is shrunk before blurring. Blurring the
/// smaller image is cheaper and, scaled back up, softer.
const SHRINK: u32 = 4;
/// The box blur's radius, in pixels of the shrunk image.
const RADIUS: usize = 3;
/// Three box blurs come close to a Gaussian blur.
const PASSES: usize = 3;

/// Blurs what is under each area in `frost` on `pixmap`, as picom's
/// `blur-background` does under translucent windows. The areas are in
/// scene coordinates, which `scale` turns into pixels.
pub(crate) fn frost(pixmap: &mut Pixmap, frost: &[Frost], scale: f32) {
    if frost.is_empty() {
        return;
    }
    let Some(blurred) = blur(pixmap) else {
        return;
    };
    #[allow(clippy::cast_precision_loss)]
    let to_pixmap = Transform::from_scale(SHRINK as f32, SHRINK as f32);
    let paint = Paint {
        shader: Pattern::new(
            blurred.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Bilinear,
            1.0,
            to_pixmap,
        ),
        ..Paint::default()
    };
    for area in frost {
        if let Some(path) = rounded_rect(area.rect, area.radius) {
            pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::from_scale(scale, scale),
                None,
            );
        }
    }
}

/// Returns a shrunk, blurred copy of `pixmap`.
fn blur(pixmap: &Pixmap) -> Option<Pixmap> {
    let (w, h) = (pixmap.width(), pixmap.height());
    let (sw, sh) = (w.div_ceil(SHRINK), h.div_ceil(SHRINK));
    let mut small = Pixmap::new(sw, sh)?;
    let src = pixmap.data();
    let (w, h, sw, sh) = (w as usize, h as usize, sw as usize, sh as usize);
    let n = SHRINK as usize;

    // Average each block of n by n pixels. The colors are premultiplied,
    // so averaging them is correct.
    let mut buf = vec![[0u32; 4]; sw * sh];
    let mut counts = vec![0u32; sw * sh];
    for y in 0..h {
        let row = &src[y * w * 4..(y + 1) * w * 4];
        let out = (y / n) * sw;
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            let i = out + x / n;
            for (sum, &v) in buf[i].iter_mut().zip(px) {
                *sum += u32::from(v);
            }
            counts[i] += 1;
        }
    }
    for (px, count) in buf.iter_mut().zip(&counts) {
        for v in px.iter_mut() {
            *v /= (*count).max(1);
        }
    }

    for _ in 0..PASSES {
        box_blur(&mut buf, sw, sh, 1, sw);
        box_blur(&mut buf, sh, sw, sw, 1);
    }

    for (out, px) in small.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(&buf) {
        for (o, &v) in out.iter_mut().zip(px) {
            *o = u8::try_from(v).unwrap_or(u8::MAX);
        }
    }
    Some(small)
}

/// Blurs `lines` lines of `len` pixels each, where consecutive pixels of a
/// line are `step` apart and consecutive lines `stride` apart. Pixels past
/// either end repeat the end pixel.
fn box_blur(buf: &mut [[u32; 4]], len: usize, lines: usize, step: usize, stride: usize) {
    let width = u32::try_from(2 * RADIUS + 1).unwrap_or(1);
    let mut line = vec![[0u32; 4]; len];
    for l in 0..lines {
        let at = |i: usize| l * stride + i * step;
        for (i, px) in line.iter_mut().enumerate() {
            *px = buf[at(i)];
        }
        // Pixel `j - RADIUS` of the line, clamped to its ends.
        let shifted = |j: usize| line[j.saturating_sub(RADIUS).min(len - 1)];
        let mut sum = [0u32; 4];
        for j in 0..=2 * RADIUS {
            for (s, v) in sum.iter_mut().zip(shifted(j)) {
                *s += v;
            }
        }
        for i in 0..len {
            for (o, s) in buf[at(i)].iter_mut().zip(sum) {
                *o = s / width;
            }
            let (add, sub) = (shifted(i + 2 * RADIUS + 1), shifted(i));
            for ((s, a), r) in sum.iter_mut().zip(add).zip(sub) {
                *s = *s + a - r;
            }
        }
    }
}

/// Returns the path of a rectangle with rounded corners.
fn rounded_rect(r: Rect, radius: f32) -> Option<Path> {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    if rad == 0.0 {
        return PathBuilder::from_rect(resvg::tiny_skia::Rect::from_xywh(r.x, r.y, r.w, r.h)?)
            .into();
    }
    // The control points that make a quarter circle from a cubic curve.
    let k = rad * 0.552_284_8;
    let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + rad, y0);
    pb.line_to(x1 - rad, y0);
    pb.cubic_to(x1 - rad + k, y0, x1, y0 + rad - k, x1, y0 + rad);
    pb.line_to(x1, y1 - rad);
    pb.cubic_to(x1, y1 - rad + k, x1 - rad + k, y1, x1 - rad, y1);
    pb.line_to(x0 + rad, y1);
    pb.cubic_to(x0 + rad - k, y1, x0, y1 - rad + k, x0, y1 - rad);
    pb.line_to(x0, y0 + rad);
    pb.cubic_to(x0, y0 + rad - k, x0 + rad - k, y0, x0 + rad, y0);
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blurring_a_flat_color_keeps_it() {
        let mut pixmap = Pixmap::new(37, 21).unwrap();
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(30, 30, 46, 255));
        let small = blur(&pixmap).unwrap();
        assert_eq!((small.width(), small.height()), (10, 6));
        for px in small.data().as_chunks::<4>().0 {
            assert_eq!(px, &[30, 30, 46, 255]);
        }
    }

    #[test]
    fn box_blur_spreads_a_point() {
        let mut buf = vec![[0u32; 4]; 9];
        buf[4] = [70, 70, 70, 70];
        box_blur(&mut buf, 9, 1, 1, 9);
        assert_eq!(buf[4][0], 10);
        assert_eq!(buf[1][0], 10);
        assert_eq!(buf[0][0], 0);
    }
}
