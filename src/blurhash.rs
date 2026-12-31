// SPDX-License-Identifier: MIT

//! What stands for a picture until it is there: a blurhash, which is the
//! picture as a few dozen characters.
//!
//! A note that links to a picture may say, beside how large the picture
//! is, what it looks like from far off (the `blurhash` field of its
//! NIP-92 `imeta` tag, as NIP-94 has it): the colour of the whole of it,
//! and how that colour changes across it and down it, in a handful of
//! slow waves. Drawn, that is the picture out of focus. It is shown in
//! the room the picture will take, while the picture is fetched; and one
//! is written for every picture attached to a note from here.
//!
//! This is [Wolt's BlurHash](https://github.com/woltapp/blurhash), read
//! and written as its reference implementation does, which the tests
//! hold it to: what is written here has to be what every other client
//! reads.
//!
//! | Characters | What they say |
//! |---|---|
//! | 1 | How many waves there are across and down, one to nine each |
//! | 1 | How strong the strongest wave is: what the others are a part of |
//! | 4 | The colour of the whole picture, as sRGB |
//! | 2 for each wave after the first | How strong it is, in red, green and blue, each one of nineteen steps |
//!
//! Each character is a figure in base 83. A blurhash is somebody else's
//! to write, as the note is: [`Blurhash::parse`] takes only one that is
//! as long as its first character says and made of those figures, and
//! what it took can always be drawn.

use std::f64::consts::PI;

/// The figures of base 83, in order.
const FIGURES: &[u8; 83] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz#$%*+,-.:;=?@[]^_{|}~";

/// The most waves there are across a picture, or down it.
const MOST_WAVES: usize = 9;

/// How many steps the strength of a wave is one of, either way from
/// none: nineteen in all.
const STEPS: f64 = 9.0;

/// What the strength of the strongest wave is counted in.
const STRONGEST_IN: f64 = 166.0;

/// How many waves a blurhash written here has along the longer side of
/// its picture, and along the shorter: what most are written with, and
/// enough to tell a sky from what is under it.
const WAVES_WRITTEN: (usize, usize) = (4, 3);

/// A blurhash that can be drawn. See the [module docs](self).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Blurhash(String);

/// Which figure of base 83 `character` is.
fn figure(character: u8) -> Option<u32> {
    FIGURES.iter().position(|figure| *figure == character).and_then(|at| u32::try_from(at).ok())
}

/// The number `characters` are, the first of them counting most. `None`
/// if one of them is no figure.
fn number(characters: &[u8]) -> Option<u32> {
    characters.iter().try_fold(0u32, |number, character| number.checked_mul(83)?.checked_add(figure(*character)?))
}

/// `number` written at the end of `written`, in `figures` figures.
fn write(number: u32, figures: u32, written: &mut String) {
    for place in (0..figures).rev() {
        let figure = (number / 83u32.pow(place)) % 83;
        written.push(usize::try_from(figure).ok().and_then(|at| FIGURES.get(at)).map_or('0', |figure| char::from(*figure)));
    }
}

/// How light `shade` of 255 is, where twice the number is twice the
/// light: what sRGB is not.
fn to_linear(shade: u32) -> f64 {
    let shade = f64::from(shade) / 255.0;
    if shade <= 0.04045 { shade / 12.92 } else { ((shade + 0.055) / 1.055).powf(2.4) }
}

/// The shade of 255 that is as light as `light`, which is between none
/// and one.
fn to_srgb(light: f64) -> u8 {
    let light = light.clamp(0.0, 1.0);
    let shade = if light <= 0.003_130_8 { light * 12.92 } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 };
    // Between 0.5 and 255.5: cut to a whole number, it is the nearest.
    (shade * 255.0 + 0.5) as u8
}

/// `value` to the power of `power`, with the sign it had.
fn sign_pow(value: f64, power: f64) -> f64 {
    value.abs().powf(power).copysign(value)
}

/// How high each of `count` waves stands at each of `side` places along
/// a side: for each place, every wave. The first wave is level, the
/// second falls once from end to end, and each one after turns once
/// more.
fn waves(side: usize, count: usize) -> Vec<Vec<f64>> {
    (0..side).map(|at| (0..count).map(|wave| (PI * at as f64 * wave as f64 / side as f64).cos()).collect()).collect()
}

/// The blurhash of the picture `rgb` is, three bytes to a pixel and
/// `width` pixels to a row, with `across` waves across it and `down`
/// down it.
fn written(rgb: &[u8], width: usize, across: usize, down: usize) -> String {
    let pixels: Vec<[f64; 3]> =
        rgb.as_chunks::<3>().0.iter().map(|pixel| pixel.map(|shade| to_linear(u32::from(shade)))).collect();
    let height = pixels.len() / width.max(1);
    let (waves_across, waves_down) = (waves(width, across), waves(height, down));

    // How much of each wave there is in the picture: the first, which
    // is level, is the colour of the whole of it.
    let mut strengths = vec![[0.0_f64; 3]; across * down];
    for (row, down_here) in pixels.chunks(width.max(1)).zip(&waves_down) {
        for (pixel, across_here) in row.iter().zip(&waves_across) {
            for (of_row, wave_down) in strengths.chunks_mut(across).zip(down_here) {
                for (strength, wave_across) in of_row.iter_mut().zip(across_here) {
                    for (part, light) in strength.iter_mut().zip(pixel) {
                        *part += wave_across * wave_down * light;
                    }
                }
            }
        }
    }
    let all = (width * height).max(1) as f64;
    let mut strengths = strengths.into_iter().enumerate().map(|(nth, strength)| {
        let counted = if nth == 0 { 1.0 } else { 2.0 };
        strength.map(|part| part * counted / all)
    });
    let whole = strengths.next().unwrap_or_default();
    let turning: Vec<[f64; 3]> = strengths.collect();

    let mut hash = String::with_capacity(4 + 2 * across * down);
    write(u32::try_from((across - 1) + (down - 1) * MOST_WAVES).unwrap_or_default(), 1, &mut hash);
    // The strongest of them, in steps of its own; the others are then
    // said as parts of it. Of none, nothing is said.
    let strongest = turning.iter().flatten().fold(0.0_f64, |strongest, part| strongest.max(part.abs()));
    let strongest = if turning.is_empty() { 0.0 } else { (strongest * STRONGEST_IN - 0.5).floor().clamp(0.0, 82.0) };
    write(strongest as u32, 1, &mut hash);
    let strongest = if turning.is_empty() { 1.0 } else { (strongest + 1.0) / STRONGEST_IN };

    let [red, green, blue] = whole.map(|light| u32::from(to_srgb(light)));
    write((red << 16) + (green << 8) + blue, 4, &mut hash);
    for strength in turning {
        // The root of what part it is: more steps for the weak ones,
        // which most are.
        let [red, green, blue] =
            strength.map(|part| (sign_pow(part / strongest, 0.5) * STEPS + STEPS + 0.5).floor().clamp(0.0, 2.0 * STEPS) as u32);
        write(red * 19 * 19 + green * 19 + blue, 2, &mut hash);
    }
    hash
}

impl Blurhash {
    /// How many waves the blurhash whose first figure is `said` has
    /// across and down. `None` if it says more than there may be.
    fn waves_said(said: u32) -> Option<(usize, usize)> {
        let said = usize::try_from(said).ok()?;
        let (across, down) = (said % MOST_WAVES + 1, said / MOST_WAVES + 1);
        (down <= MOST_WAVES).then_some((across, down))
    }

    /// `said` as a blurhash, if it is one: made of the figures of base
    /// 83, and as many of them as its first says there are.
    pub fn parse(said: &str) -> Option<Self> {
        let characters = said.as_bytes();
        let (across, down) = Self::waves_said(figure(*characters.first()?)?)?;
        let whole = characters.len() == 4 + 2 * across * down && characters.iter().all(|character| figure(*character).is_some());
        whole.then(|| Self(said.to_string()))
    }

    /// As it is written.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The blurhash of the picture `rgb` is, three bytes to a pixel,
    /// `width` pixels across and `height` down: with more waves along
    /// its longer side (see [`WAVES_WRITTEN`]). `None` if `rgb` is no
    /// such picture. What it costs goes by how many pixels there are:
    /// it is for a picture made small first.
    pub fn of(rgb: &[u8], width: u32, height: u32) -> Option<Self> {
        let (across, down) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
        if across == 0 || down == 0 || rgb.len() != across.checked_mul(down)?.checked_mul(3)? {
            return None;
        }
        let (longer, shorter) = WAVES_WRITTEN;
        let (waves_across, waves_down) = if width >= height { (longer, shorter) } else { (shorter, longer) };
        Some(Self(written(rgb, across, waves_across, waves_down)))
    }

    /// The picture it is of, out of focus, `width` pixels across and
    /// `height` down: four bytes to a pixel, none of them seen through.
    pub fn pixels(&self, width: u32, height: u32) -> Vec<u8> {
        let characters = self.0.as_bytes();
        let said = |from: usize, figures: usize| characters.get(from..from + figures).and_then(number).unwrap_or_default();
        let (across, down) = Self::waves_said(said(0, 1)).unwrap_or((1, 1));
        let strongest = f64::from(said(1, 1) + 1) / STRONGEST_IN;

        let whole = said(2, 4);
        let mut strengths = vec![[whole >> 16, (whole >> 8) & 255, whole & 255].map(to_linear)];
        strengths.extend((1..across * down).map(|nth| {
            let steps = said(4 + nth * 2, 2);
            [steps / (19 * 19), (steps / 19) % 19, steps % 19]
                .map(|steps| sign_pow((f64::from(steps) - STEPS) / STEPS, 2.0) * strongest)
        }));

        let (width, height) = (usize::try_from(width).unwrap_or_default(), usize::try_from(height).unwrap_or_default());
        let (waves_across, waves_down) = (waves(width, across), waves(height, down));
        let mut rgba = Vec::with_capacity(width * height * 4);
        for down_here in &waves_down {
            for across_here in &waves_across {
                let mut light = [0.0_f64; 3];
                for (of_row, wave_down) in strengths.chunks(across).zip(down_here) {
                    for (strength, wave_across) in of_row.iter().zip(across_here) {
                        for (sum, part) in light.iter_mut().zip(strength) {
                            *sum += part * wave_across * wave_down;
                        }
                    }
                }
                rgba.extend(light.map(to_srgb));
                rgba.push(u8::MAX);
            }
        }
        rgba
    }
}

#[cfg(test)]
mod tests {
    use super::{Blurhash, written};

    /// A picture `width` by `height` whose every pixel is a colour that
    /// goes by where it is: the one the reference implementation was
    /// given, for what the tests hold this one to.
    fn picture(width: u32, height: u32) -> Vec<u8> {
        let pixel = |x: u32, y: u32| [(x * 255) / (width - 1), (y * 255) / (height - 1), ((x + 2 * y) * 37) % 256];
        (0..height).flat_map(|y| (0..width).flat_map(move |x| pixel(x, y))).map(|shade| shade as u8).collect()
    }

    /// `rgba` as the reference implementation prints pixels: each as six
    /// figures of hex, without what says how far it is seen through.
    fn hex(rgba: &[u8]) -> String {
        let pixels = rgba.chunks(4).map(|pixel| format!("{:02x}{:02x}{:02x}", pixel[0], pixel[1], pixel[2]));
        pixels.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_picture_is_written_as_the_reference_implementation_writes_it() {
        // What `blurHashForPixels` of woltapp/blurhash (C) makes of the
        // same pictures.
        assert_eq!(written(&picture(32, 24), 32, 4, 3), "L$Hewb2pwwX8l_WDjse;gIfjfQfj");
        assert_eq!(written(&picture(24, 32), 24, 3, 4), "T$HoE}2rwwl^WDjsgIfjfQnmWpjs");
        assert_eq!(written(&picture(8, 8), 8, 1, 1), "00I5Yo");
        assert_eq!(
            written(&picture(48, 40), 48, 9, 9),
            "|$HetX2s$4SzjskBa{ofWpl|axjsf7fQf7fQf7fQgafkfRfifQfifQfifQnma}jrfPfQfQfQfQfQfjfPfRfRfPfQfPfPfQoMa}jufPfQfRfQfRfQe:fQfPfRfRfPfQfPfQofa}jtfRfPfQfRfQfQe;fPfQfPfRfRfPfPfQ"
        );
        // One colour all over; and none.
        assert_eq!(written(&[200; 16 * 16 * 3], 16, 4, 3), "LBN17T~qfQ~q~qoffQoffQfQfQfQ");
        assert_eq!(written(&[0; 16 * 16 * 3], 16, 4, 3), "L00000fQfQfQfQfQfQfQfQfQfQfQ");
    }

    #[test]
    fn a_picture_has_more_waves_along_its_longer_side() {
        let wide = Blurhash::of(&picture(32, 24), 32, 24).unwrap();
        assert_eq!(wide.as_str(), "L$Hewb2pwwX8l_WDjse;gIfjfQfj");
        let tall = Blurhash::of(&picture(24, 32), 24, 32).unwrap();
        assert_eq!(tall.as_str(), "T$HoE}2rwwl^WDjsgIfjfQnmWpjs");
        // What it wrote, it reads.
        assert_eq!(Blurhash::parse(wide.as_str()), Some(wide));
        assert_eq!(Blurhash::parse(tall.as_str()), Some(tall));

        // What is no picture of that size has none.
        assert_eq!(Blurhash::of(&[], 0, 0), None);
        assert_eq!(Blurhash::of(&picture(32, 24), 32, 23), None);
        assert_eq!(Blurhash::of(&[0; 5], 1, 1), None);
    }

    #[test]
    fn a_blurhash_is_drawn_as_the_reference_implementation_draws_it() {
        let drawn = |hash: &str, width: u32, height: u32| hex(&Blurhash::parse(hash).unwrap().pixels(width, height));
        // What `decodeToArray` of woltapp/blurhash (C) makes of the same
        // blurhashes: the two that NIP-92 gives as examples first.
        assert_eq!(
            drawn("LEHV6nWB2yk8pyo0adR*.7kCMdnj", 4, 3),
            "87a4b1 a1adb1 b5b4ab a0acae 7c9aa9 94949a a49186 92989b 7c909a 908684 a38268 948c86"
        );
        assert_eq!(
            drawn("eVF$^OI:${M{o#*0-nNFxakD-?xVM}WEWB%iNKxvR-oetmo#R-aen$", 4, 4),
            "bce0f3 bcdfec bbdcf1 abcae2 8f9c61 879260 7b989e 838b70 73997e 608d7e 688883 7b8759 677161 726a54 596762 908066"
        );
        // One colour and no waves.
        assert_eq!(drawn("00OZZy", 2, 2), "d51e78 d51e78 d51e78 d51e78");
        // Every figure the last there is: more than a colour or a
        // strength can be, which is drawn as the most it can.
        assert_eq!(drawn("L~~~~~~~~~~~~~~~~~~~~~~~~~~~", 3, 2), "ff004c ffad00 ff0024 ffad00 ffad00 ffad00");

        // Each pixel is four bytes, the last of which says it is not
        // seen through; and no pixels are none.
        let pixels = Blurhash::parse("00OZZy").unwrap().pixels(5, 3);
        assert_eq!(pixels.len(), 5 * 3 * 4);
        assert!(pixels.chunks(4).all(|pixel| pixel[3] == 255));
        assert!(Blurhash::parse("00OZZy").unwrap().pixels(0, 7).is_empty());
    }

    #[test]
    fn what_is_drawn_of_a_picture_is_the_picture_from_far_off() {
        // Red at the left and green at the bottom, as the picture is.
        let blurhash = Blurhash::of(&picture(32, 24), 32, 24).unwrap();
        let drawn = blurhash.pixels(8, 6);
        let at = |x: usize, y: usize| &drawn[(x + y * 8) * 4..][..3];
        assert!(at(7, 0)[0] > at(0, 0)[0].saturating_add(100), "redder to the right: {:?} {:?}", at(0, 0), at(7, 0));
        assert!(at(0, 5)[1] > at(0, 0)[1].saturating_add(100), "greener further down: {:?} {:?}", at(0, 0), at(0, 5));
    }

    #[test]
    fn only_what_is_as_long_as_it_says_and_made_of_the_figures_is_a_blurhash() {
        assert!(Blurhash::parse("LEHV6nWB2yk8pyo0adR*.7kCMdnj").is_some());
        assert!(Blurhash::parse("00OZZy").is_some());
        for said in [
            "",
            "L",
            // A figure short, and one over.
            "LEHV6nWB2yk8pyo0adR*.7kCMdn",
            "LEHV6nWB2yk8pyo0adR*.7kCMdnjj",
            // A character that is no figure: in the middle, and first.
            "LEHV6nWB2yk8pyo0adR*.7kCMd j",
            "LEHV6nWB2yk8pyo0adR*.7kCMd\"j",
            " 0OZZy",
            // One that is not one byte, where two figures would stand.
            "00OZ\u{e9}",
        ] {
            assert_eq!(Blurhash::parse(said), None, "{said:?}");
        }
        // Its first figure says how long it is: nine waves each way is
        // the most, and the two figures after that say more.
        let nine_each_way = format!("|{}", "0".repeat(3 + 2 * 81));
        assert!(Blurhash::parse(&nine_each_way).is_some());
        for more in ['}', '~'] {
            let said = format!("{more}{}", "0".repeat(3 + 2 * 90));
            assert_eq!(Blurhash::parse(&said), None, "{more}");
        }
    }
}
