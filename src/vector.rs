// SPDX-License-Identifier: MIT

//! Drawings (SVG): told from other pictures, read, and drawn as pixels at
//! the size they are wanted at.
//!
//! A drawing is not pixels but what to draw, and is as sharp at any size.
//! It is read and drawn here once, by `resvg`, to the pixels it takes
//! where it is shown, and is from then on a picture like any other (see
//! [`crate::images`]): nothing of it is drawn again while it shows.
//!
//! One comes from wherever a note or a page says, as any picture does,
//! and is text that says what to do. So what it may ask for is held to
//! what is drawn from the text itself:
//!
//! | What a drawing may say | What is done |
//! |---|---|
//! | Shapes, paths, colours, gradients, filters | Drawn |
//! | A picture inside it, as an address or as data | Left out: nothing is fetched or read for it, and no file of this machine is opened |
//! | Text | Left out: no font is given to it |
//! | Scripts, links, animation | Nothing: they are not read as anything to do |
//! | Entities of its own (`<!ENTITY`) | Refused whole: a few lines of them can stand for gigabytes |
//! | Compressed (`.svgz`) | Refused: how large it is can't be known before it is read |
//! | More than [`MAX_BYTES`] of text, or to be drawn larger than [`LARGEST_SIDE`] a side | Refused |

use std::sync::Arc;

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{ImageHrefResolver, Options, Tree};

/// How many bytes of text a drawing may be.
pub const MAX_BYTES: usize = 1024 * 1024;

/// How many pixels a side a drawing is drawn at the most.
pub const LARGEST_SIDE: u32 = 4096;

/// How far into what came a drawing is to say that it is one.
const TOLD_WITHIN: usize = 4096;

/// Whether `bytes` are a drawing: text that starts as markup does and
/// names what it is early on. Not one that is compressed.
pub fn is_svg(bytes: &[u8]) -> bool {
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes).trim_ascii_start();
    let head = text.get(..TOLD_WITHIN.min(text.len())).unwrap_or(text);
    text.first() == Some(&b'<') && head.windows(4).any(|window| window.eq_ignore_ascii_case(b"<svg"))
}

/// A drawing, read.
pub struct Drawing(Tree);

/// The drawing `bytes` are, held to what the [module](self) says one may
/// ask for.
pub fn read(bytes: &[u8]) -> Result<Drawing, String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!("a drawing of {} bytes is more than is read", bytes.len()));
    }
    if !is_svg(bytes) {
        return Err("not a drawing".to_string());
    }
    if bytes.windows(8).any(|window| window.eq_ignore_ascii_case(b"<!ENTITY")) {
        return Err("a drawing with entities of its own is not read".to_string());
    }
    // No picture is fetched or opened for it, whatever it names, and it
    // is given no font: the options start with none.
    let options = Options {
        image_href_resolver: ImageHrefResolver {
            resolve_data: Box::new(|_, _: Arc<Vec<u8>>, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Options::default()
    };
    Tree::from_data(bytes, &options).map(Drawing).map_err(|e| e.to_string())
}

impl Drawing {
    /// How wide and how tall it says it is, in its own measure: both
    /// more than nothing.
    pub fn size(&self) -> (f32, f32) {
        let size = self.0.size();
        (size.width().max(f32::MIN_POSITIVE), size.height().max(f32::MIN_POSITIVE))
    }

    /// It, drawn `across` pixels by `down`, all of it, on nothing: where
    /// it draws nothing, the pixels are see-through. `None` if that is no
    /// size to draw at.
    pub fn drawn(&self, across: u32, down: u32) -> Option<image::RgbaImage> {
        if across == 0 || down == 0 || across > LARGEST_SIDE || down > LARGEST_SIDE {
            return None;
        }
        let (width, height) = self.size();
        let mut pixmap = Pixmap::new(across, down)?;
        resvg::render(&self.0, Transform::from_scale(across as f32 / width, down as f32 / height), &mut pixmap.as_mut());
        // Drawn with each colour already scaled by how solid it is, and
        // kept as pictures are, with it apart.
        let mut pixels = Vec::with_capacity(across as usize * down as usize * 4);
        for pixel in pixmap.pixels() {
            let colour = pixel.demultiply();
            pixels.extend([colour.red(), colour.green(), colour.blue(), colour.alpha()]);
        }
        image::RgbaImage::from_raw(across, down, pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::{LARGEST_SIDE, MAX_BYTES, is_svg, read};

    /// A drawing 20 by 10: red all over, and what `more` says besides.
    fn drawing(more: &str) -> String {
        format!(
            r##"<?xml version="1.0"?>
            <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="20" height="10">
              <rect width="20" height="10" fill="#ff0000"/>{more}
            </svg>"##
        )
    }

    #[test]
    fn a_drawing_is_told_from_what_is_none() {
        assert!(is_svg(drawing("").as_bytes()));
        assert!(is_svg(b"\xef\xbb\xbf  \n<svg viewBox='0 0 1 1'/>"));
        assert!(is_svg(b"<!-- a comment first --><SVG></SVG>"));
        for other in [&b"\x89PNG\r\n\x1a\n"[..], b"<html><body>svg</body></html>", b"svg <svg>", b"", b"\x1f\x8b\x08\x00"] {
            assert!(!is_svg(other), "{other:?}");
        }
    }

    #[test]
    fn a_drawing_is_drawn_at_the_size_it_is_asked_for_and_is_see_through_where_it_draws_nothing() {
        let read_in = read(drawing("").as_bytes()).unwrap();
        assert_eq!(read_in.size(), (20.0, 10.0));
        // Larger than it says it is, and as sharp: every pixel is what
        // was drawn there.
        let drawn = read_in.drawn(200, 100).unwrap();
        assert_eq!(drawn.dimensions(), (200, 100));
        assert!(drawn.pixels().all(|pixel| pixel.0 == [255, 0, 0, 255]));

        // Half of it left empty: those pixels are see-through, and the
        // colour of one drawn half solid is the colour itself.
        let half = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10">
            <rect width="10" height="10" fill="#00ff00" fill-opacity="0.5"/></svg>"##;
        let drawn = read(half.as_bytes()).unwrap().drawn(20, 10).unwrap();
        assert_eq!(drawn.get_pixel(15, 5).0[3], 0);
        let solid = drawn.get_pixel(5, 5).0;
        assert_eq!((solid[0], solid[1], solid[2]), (0, 255, 0));
        assert!((120..=135).contains(&solid[3]), "{solid:?}");

        // No size at all, and one past what is drawn, are none.
        assert!(read_in.drawn(0, 10).is_none());
        assert!(read_in.drawn(LARGEST_SIDE + 1, 10).is_none());
    }

    #[test]
    fn what_a_drawing_names_besides_is_left_out_and_nothing_is_opened_for_it() {
        // A picture by address, a file of this machine, one as data, and
        // text: the drawing is drawn, and none of them is.
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
        let names = format!(
            r##"<image width="20" height="10" xlink:href="https://example.com/a.png"/>
                <image width="20" height="10" xlink:href="/etc/hostname"/>
                <image width="20" height="10" xlink:href="data:image/png;base64,{png}"/>
                <text x="1" y="9" font-size="9" fill="#0000ff">MMMM</text>
                <script>alert(1)</script>"##
        );
        let drawn = read(drawing(&names).as_bytes()).unwrap().drawn(20, 10).unwrap();
        assert!(drawn.pixels().all(|pixel| pixel.0 == [255, 0, 0, 255]));
    }

    #[test]
    fn what_may_be_more_than_it_looks_is_refused() {
        let entities = r#"<!DOCTYPE svg [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;&a;&a;">]>
            <svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><desc>&b;</desc></svg>"#;
        assert!(read(entities.as_bytes()).is_err());
        // Compressed: not told as a drawing at all.
        assert!(read(b"\x1f\x8b\x08\x00\x00\x00\x00\x00").is_err());
        // Too much of it.
        let long = drawing(&"<g/>".repeat(MAX_BYTES / 4));
        assert!(read(long.as_bytes()).is_err());
        // And what only starts like one.
        assert!(read(b"<svg").is_err());
    }
}
