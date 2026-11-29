//! A small writer for the SVG subset the scene uses.
//!
//! Every string written into the document goes through [`escape`], so text
//! from a theme, such as its name, cannot change the document's structure.

use std::fmt::{self, Write as _};

use motif_core::Color;

use crate::geom::Rect;

/// How a run of text is drawn.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TextStyle {
    pub(crate) size: f32,
    pub(crate) color: Color,
    pub(crate) opacity: f32,
    pub(crate) bold: bool,
    pub(crate) anchor: Anchor,
}

impl TextStyle {
    pub(crate) fn new(size: f32, color: Color) -> Self {
        Self {
            size,
            color,
            opacity: 1.0,
            bold: false,
            anchor: Anchor::Start,
        }
    }

    pub(crate) fn bold(self) -> Self {
        Self { bold: true, ..self }
    }

    pub(crate) fn opacity(self, opacity: f32) -> Self {
        Self { opacity, ..self }
    }

    pub(crate) fn anchor(self, anchor: Anchor) -> Self {
        Self { anchor, ..self }
    }
}

/// Which point of a run of text its position names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Anchor {
    Start,
    Middle,
    End,
}

/// An SVG document under construction.
#[derive(Debug)]
pub(crate) struct Svg {
    buf: String,
}

impl Svg {
    /// Starts a document `width` by `height` scene pixels in size, drawn
    /// in `font_family` unless an element says otherwise.
    pub(crate) fn new(width: f32, height: f32, font_family: &str) -> Self {
        let mut buf = String::with_capacity(64 * 1024);
        let _ = write!(
            buf,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" xml:space="preserve" font-family="{family}">"#,
            w = Num(width),
            h = Num(height),
            family = Escaped(&font_family_list(font_family)),
        );
        buf.push('\n');
        Self { buf }
    }

    /// Finishes the document.
    pub(crate) fn finish(mut self) -> String {
        self.buf.push_str("</svg>\n");
        self.buf
    }

    /// Writes a comment naming the component that follows, which keeps
    /// snapshots readable.
    pub(crate) fn comment(&mut self, name: &str) {
        let name: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
        let _ = writeln!(self.buf, "<!-- {name} -->");
    }

    /// Fills a rectangle.
    pub(crate) fn rect(&mut self, r: Rect, fill: Color) {
        self.rounded_rect(r, 0.0, fill, 1.0);
    }

    /// Fills a rectangle with rounded corners, `opacity` from 0 to 1.
    pub(crate) fn rounded_rect(&mut self, r: Rect, radius: f32, fill: Color, opacity: f32) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let _ = write!(
            self.buf,
            r#"<rect x="{}" y="{}" width="{}" height="{}""#,
            Num(r.x),
            Num(r.y),
            Num(r.w),
            Num(r.h)
        );
        if radius > 0.0 {
            let _ = write!(self.buf, r#" rx="{}""#, Num(radius));
        }
        let _ = write!(self.buf, r#" fill="{fill}""#);
        opacity_attr(&mut self.buf, "fill-opacity", opacity);
        self.buf.push_str("/>\n");
    }

    /// Strokes the outline of a rectangle, centered on its edges.
    pub(crate) fn stroke_rect(
        &mut self,
        r: Rect,
        radius: f32,
        color: Color,
        width: f32,
        opacity: f32,
    ) {
        let _ = write!(
            self.buf,
            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="none" stroke="{color}" stroke-width="{}""#,
            Num(r.x),
            Num(r.y),
            Num(r.w),
            Num(r.h),
            Num(radius),
            Num(width)
        );
        opacity_attr(&mut self.buf, "stroke-opacity", opacity);
        self.buf.push_str("/>\n");
    }

    /// Draws a straight line.
    pub(crate) fn line(&mut self, from: (f32, f32), to: (f32, f32), color: Color, width: f32) {
        let _ = writeln!(
            self.buf,
            r#"<path d="M{} {}L{} {}" stroke="{color}" stroke-width="{}"/>"#,
            Num(from.0),
            Num(from.1),
            Num(to.0),
            Num(to.1),
            Num(width)
        );
    }

    /// Strokes a path given in SVG path syntax. The path must come from
    /// this crate, never from a theme.
    pub(crate) fn stroke_path(&mut self, d: &str, color: Color, width: f32) {
        let _ = writeln!(
            self.buf,
            r#"<path d="{}" fill="none" stroke="{color}" stroke-width="{}"/>"#,
            Escaped(d),
            Num(width)
        );
    }

    /// Fills a path given in SVG path syntax. The path must come from this
    /// crate, never from a theme.
    pub(crate) fn path(&mut self, d: &str, fill: Color, opacity: f32) {
        let _ = write!(self.buf, r#"<path d="{}" fill="{fill}""#, Escaped(d));
        opacity_attr(&mut self.buf, "fill-opacity", opacity);
        self.buf.push_str("/>\n");
    }

    /// Writes a run of text whose baseline starts at `x`, `y`.
    pub(crate) fn text(&mut self, x: f32, y: f32, style: TextStyle, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        let _ = write!(
            self.buf,
            r#"<text x="{}" y="{}" font-size="{}" fill="{}""#,
            Num(x),
            Num(y),
            Num(style.size),
            style.color
        );
        if style.bold {
            self.buf.push_str(r#" font-weight="bold""#);
        }
        match style.anchor {
            Anchor::Start => {}
            Anchor::Middle => self.buf.push_str(r#" text-anchor="middle""#),
            Anchor::End => self.buf.push_str(r#" text-anchor="end""#),
        }
        opacity_attr(&mut self.buf, "fill-opacity", style.opacity);
        let _ = writeln!(self.buf, ">{}</text>", Escaped(text));
    }

    /// Writes a run of text in a different font family list, such as one
    /// with a CJK font for the workspace names.
    pub(crate) fn text_in(&mut self, family: &str, x: f32, y: f32, style: TextStyle, text: &str) {
        let _ = write!(self.buf, r#"<g font-family="{}">"#, Escaped(family));
        self.text(x, y, style, text);
        self.buf.push_str("</g>\n");
    }

    /// Opens a group clipped to a rectangle; close it with [`Svg::end`].
    pub(crate) fn begin_clip(&mut self, id: &str, r: Rect) {
        let _ = writeln!(
            self.buf,
            r#"<clipPath id="{id}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath><g clip-path="url(#{id})">"#,
            Num(r.x),
            Num(r.y),
            Num(r.w),
            Num(r.h)
        );
    }

    /// Closes the group opened last.
    pub(crate) fn end(&mut self) {
        self.buf.push_str("</g>\n");
    }

    /// Draws a soft shadow around a rounded rectangle, as picom does for
    /// floating windows. The shadow is left out under the rectangle itself,
    /// which is drawn translucent on top of it. A document has at most one.
    pub(crate) fn shadow(&mut self, r: Rect, radius: f32, spread: f32, opacity: f32) {
        let outer = r.inset(-3.0 * spread);
        let _ = writeln!(
            self.buf,
            r#"<filter id="shadow" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="{}"/></filter>"#,
            Num(spread / 2.0)
        );
        let _ = writeln!(
            self.buf,
            r#"<clipPath id="outside"><path clip-rule="evenodd" d="{} {}"/></clipPath>"#,
            rect_path(outer, 0.0),
            rect_path(r, radius)
        );
        let _ = write!(
            self.buf,
            r#"<g clip-path="url(#outside)"><rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="black" filter="url(#shadow)""#,
            Num(r.x - spread / 2.0),
            Num(r.y - spread / 2.0),
            Num(r.w + spread),
            Num(r.h + spread),
            Num(radius)
        );
        opacity_attr(&mut self.buf, "fill-opacity", opacity);
        self.buf.push_str("/></g>\n");
    }
}

/// Returns the path of a rectangle with rounded corners.
pub(crate) fn rect_path(r: Rect, radius: f32) -> String {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0);
    if rad <= 0.0 {
        return format!(
            "M{} {}H{}V{}H{}Z",
            Num(r.x),
            Num(r.y),
            Num(r.right()),
            Num(r.bottom()),
            Num(r.x)
        );
    }
    format!(
        "M{x0} {y}H{x1}A{r} {r} 0 0 1 {xr} {y0}V{y1}A{r} {r} 0 0 1 {x1} {yb}H{x0}A{r} {r} 0 0 1 {x} {y1}V{y0}A{r} {r} 0 0 1 {x0} {y}Z",
        x = Num(r.x),
        y = Num(r.y),
        x0 = Num(r.x + rad),
        x1 = Num(r.right() - rad),
        xr = Num(r.right()),
        y0 = Num(r.y + rad),
        y1 = Num(r.bottom() - rad),
        yb = Num(r.bottom()),
        r = Num(rad),
    )
}

/// The font family list for the scene: the chosen family, then the generic
/// monospace family.
pub(crate) fn font_family_list(family: &str) -> String {
    // A family name with a quote in it could not be quoted, so it is
    // dropped; the generic family still applies.
    if family.contains(['\'', '"', ',', ';']) || family.is_empty() {
        "monospace".to_owned()
    } else {
        format!("'{family}', monospace")
    }
}

fn opacity_attr(buf: &mut String, name: &str, opacity: f32) {
    if opacity < 1.0 {
        let _ = write!(buf, r#" {name}="{}""#, Num(opacity.max(0.0)));
    }
}

/// A number written with at most two decimals and no trailing zeros, so a
/// scene always serializes to the same text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Num(pub(crate) f32);

impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let v = (self.0 * 100.0).round() / 100.0;
        // Avoid writing "-0".
        let v = if v == 0.0 { 0.0 } else { v };
        write!(f, "{v}")
    }
}

/// Text escaped for use in SVG character data and attribute values.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Escaped<'a>(pub(crate) &'a str);

impl fmt::Display for Escaped<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for c in self.0.chars() {
            match c {
                '&' => f.write_str("&amp;")?,
                '<' => f.write_str("&lt;")?,
                '>' => f.write_str("&gt;")?,
                '"' => f.write_str("&quot;")?,
                '\'' => f.write_str("&apos;")?,
                // Line breaks and tabs would be kept as is by
                // xml:space="preserve"; a line of the scene is one line.
                '\t' | '\n' | '\r' => f.write_char(' ')?,
                // Characters XML 1.0 does not allow at all.
                c if c.is_control() || c == '\u{fffe}' || c == '\u{ffff}' => {
                    f.write_char('\u{fffd}')?;
                }
                c => f.write_char(c)?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup_and_control_characters() {
        let hostile = "<script>&\"'\u{0}\u{1b}]\n";
        assert_eq!(
            Escaped(hostile).to_string(),
            "&lt;script&gt;&amp;&quot;&apos;\u{fffd}\u{fffd}] "
        );
    }

    #[test]
    fn writes_numbers_the_same_way_every_time() {
        assert_eq!(Num(13.333_333).to_string(), "13.33");
        assert_eq!(Num(-0.001).to_string(), "0");
        assert_eq!(Num(1600.0).to_string(), "1600");
    }

    #[test]
    fn refuses_family_names_that_cannot_be_quoted() {
        assert_eq!(font_family_list("Iosevka"), "'Iosevka', monospace");
        assert_eq!(font_family_list("a'b"), "monospace");
    }
}
