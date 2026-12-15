//! Images placed directly with the kitty graphics protocol (no unicode placeholders).
//!
//! Konsole (and some others) understand kitty's graphics commands but not the
//! placeholder variant ratatui-image uses, so lazyfile places the image itself after
//! each frame: transmit a PNG at the preview's position, delete it when it should go.
use base64::Engine;
use ratatui::layout::Rect;
use std::io::Write;
use std::path::PathBuf;

/// Two image ids, used in turn: the next picture is sent and placed before the one on
/// screen is deleted, so stepping through pictures never shows an empty panel between.
const IDS: [u32; 2] = [7311, 7312];

/// An image to show: path, cell area, PNG bytes, pixel size.
pub type Want<'a> = Option<(&'a PathBuf, Rect, &'a [u8], (u32, u32))>;

#[derive(Default)]
pub struct Direct {
    /// What is on screen now: (path, cell area, which picture: its bytes' address and
    /// length, so another page of the same file is placed anew).
    placed: Option<(PathBuf, Rect, usize, usize)>,
    /// Which of [`IDS`] the picture on screen has.
    slot: usize,
}

/// Cell size of an image of `px` pixels fitted into `area` (font cell `font` pixels).
pub fn fit(px: (u32, u32), area: Rect, font: (u16, u16)) -> (u16, u16) {
    let (fw, fh) = (font.0.max(1) as f64, font.1.max(1) as f64);
    let (w, h) = (px.0.max(1) as f64, px.1.max(1) as f64);
    let scale = (area.width as f64 * fw / w).min(area.height as f64 * fh / h).min(1.0);
    let cols = ((w * scale / fw).ceil() as u16).clamp(1, area.width.max(1));
    let rows = ((h * scale / fh).ceil() as u16).clamp(1, area.height.max(1));
    (cols, rows)
}

impl Direct {
    /// Show `want` (path, area, png, pixel size), or nothing. Writes only on change.
    pub fn sync(&mut self, out: &mut impl Write, want: Want, font: (u16, u16)) -> std::io::Result<()> {
        let key = want.map(|(p, r, png, _)| (p.clone(), r, png.as_ptr() as usize, png.len()));
        if key == self.placed {
            return Ok(());
        }
        let old = self.placed.take().map(|_| IDS[self.slot]);
        if let Some((path, area, png, px)) = want {
            self.slot = 1 - self.slot;
            let id = IDS[self.slot];
            let (cols, rows) = fit(px, area, font);
            let b64 = base64::engine::general_purpose::STANDARD.encode(png);
            // save cursor, go to the area, transmit in 4096 byte chunks, restore
            write!(out, "\x1b7\x1b[{};{}H", area.y + 1, area.x + 1)?;
            let chunks: Vec<&[u8]> = b64.as_bytes().chunks(4096).collect();
            for (i, c) in chunks.iter().enumerate() {
                let more = u8::from(i + 1 < chunks.len());
                if i == 0 {
                    write!(out, "\x1b_Ga=T,f=100,t=d,q=2,C=1,i={id},c={cols},r={rows},m={more};")?;
                } else {
                    write!(out, "\x1b_Gm={more};")?;
                }
                out.write_all(c)?;
                write!(out, "\x1b\\")?;
            }
            write!(out, "\x1b8")?;
            self.placed = Some((path.clone(), area, png.as_ptr() as usize, png.len()));
        }
        // the old picture goes once the new one is there
        if let Some(id) = old {
            write!(out, "\x1b_Ga=d,d=I,i={id},q=2\x1b\\")?;
        }
        out.flush()
    }

    /// Remove the image (before quitting or handing the terminal to another program).
    pub fn clear(&mut self, out: &mut impl Write) {
        if self.placed.take().is_some() {
            let _ = write!(out, "\x1b_Ga=d,d=I,i={},q=2\x1b\\", IDS[self.slot]);
            let _ = out.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_keeping_aspect() {
        let area = Rect::new(0, 0, 40, 20);
        // 10×20 px cells: the area is 400×400 px; a 800×400 image becomes 400×200 px
        assert_eq!(fit((800, 400), area, (10, 20)), (40, 10));
        // small images aren't enlarged
        assert_eq!(fit((50, 40), area, (10, 20)), (5, 2));
    }

    #[test]
    fn writes_once_and_deletes() {
        let mut d = Direct::default();
        let mut out = Vec::new();
        let p = PathBuf::from("/x.png");
        let area = Rect::new(5, 3, 10, 10);
        d.sync(&mut out, Some((&p, area, b"PNGDATA", (10, 10))), (10, 20)).unwrap();
        let s = String::from_utf8_lossy(&out).to_string();
        assert!(s.contains("a=T,f=100"));
        assert!(s.contains("\x1b[4;6H"));
        out.clear();
        d.sync(&mut out, Some((&p, area, b"PNGDATA", (10, 10))), (10, 20)).unwrap();
        assert!(out.is_empty(), "nothing changed: nothing written");
        // another picture: placed under the other id, then the first one deleted
        out.clear();
        let q = PathBuf::from("/y.png");
        d.sync(&mut out, Some((&q, area, b"OTHER", (10, 10))), (10, 20)).unwrap();
        let s = String::from_utf8_lossy(&out).to_string();
        let (put, del) = (s.find("a=T").unwrap(), s.find("a=d").unwrap());
        assert!(put < del, "new first, then the old one goes: {s:?}");
        assert!(s[put..].contains(&format!("i={}", IDS[0])) || s[put..].contains(&format!("i={}", IDS[1])));
        assert_ne!(s[put..del].contains(&format!("i={}", IDS[0])), s[del..].contains(&format!("i={}", IDS[0])), "two different ids");
        out.clear();
        d.sync(&mut out, None, (10, 20)).unwrap();
        assert!(String::from_utf8_lossy(&out).contains("a=d"));
    }
}
