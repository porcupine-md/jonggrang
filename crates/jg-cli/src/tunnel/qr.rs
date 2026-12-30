//! The pairing QR code `tunnel pair` shows: the `jonggrang://pair?…` URI
//! as Unicode half blocks, dark modules on a light background with a
//! light quiet zone, so phones scan it on dark terminal themes too.

use qrcode::{Color, EcLevel, QrCode};

/// Light modules around the code (each side). The QR spec asks for 4;
/// phone scanners read 2 reliably, and 4 more columns matter on an
/// 80-column terminal.
const QUIET: usize = 2;

/// Black on bright white, and back to the terminal's colours.
const ON: &str = "\x1b[30;107m";
const OFF: &str = "\x1b[0m";

/// The QR code for `data` as terminal lines, at most `max_cols` wide:
/// medium error correction if it fits, else low. `Err(cols)`: the
/// terminal is too narrow, the code needs `cols` columns.
pub fn render(data: &str, max_cols: usize) -> Result<String, usize> {
    let mut need = usize::MAX;
    for ec in [EcLevel::M, EcLevel::L] {
        let Ok(code) = QrCode::with_error_correction_level(data, ec) else {
            continue;
        };
        let cols = code.width() + 2 * QUIET;
        if cols <= max_cols {
            return Ok(half_blocks(&code));
        }
        need = need.min(cols);
    }
    Err(need)
}

fn half_blocks(code: &QrCode) -> String {
    let w = code.width();
    let colors = code.to_colors();
    let side = w + 2 * QUIET;
    // In padded coordinates: true for a dark module.
    let dark = |x: usize, y: usize| {
        x >= QUIET
            && y >= QUIET
            && x < QUIET + w
            && y < QUIET + w
            && colors[(y - QUIET) * w + (x - QUIET)] == Color::Dark
    };
    let mut out = String::new();
    for y in (0..side).step_by(2) {
        out.push_str(ON);
        for x in 0..side {
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push_str(OFF);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turns rendered half blocks back into pixels (each module 4×4) and
    /// decodes them with an independent QR reader.
    fn decode(art: &str) -> String {
        let rows: Vec<Vec<char>> = art
            .lines()
            .map(|l| l.replace(ON, "").replace(OFF, "").chars().collect())
            .collect();
        let w = rows[0].len();
        let h = rows.len() * 2;
        let dark = |x: usize, y: usize| match rows[y / 2][x] {
            '█' => true,
            '▀' => y.is_multiple_of(2),
            '▄' => !y.is_multiple_of(2),
            _ => false,
        };
        const S: usize = 4;
        // A wider white margin, as the phone sees the light frame on a
        // dark terminal.
        const M: usize = 8 * S;
        let (pw, ph) = (w * S + 2 * M, h * S + 2 * M);
        let mut img = rqrr::PreparedImage::prepare_from_greyscale(pw, ph, |x, y| {
            if x < M || y < M || x >= M + w * S || y >= M + h * S {
                return 255;
            }
            if dark((x - M) / S, (y - M) / S) {
                0
            } else {
                255
            }
        });
        let grids = img.detect_grids();
        assert_eq!(grids.len(), 1, "one QR code in the art");
        grids[0].decode().expect("the QR code decodes").1
    }

    #[test]
    fn tunnel_pair_qr_decodes_to_the_uri() {
        // An iroh pairing URI of realistic size: a compact ticket (relay
        // and two direct addresses).
        let ticket = format!("jgt1{}", "a".repeat(300));
        let uri = format!(
            "jonggrang://pair?v=1&ticket={ticket}&code=ABCD-EFGH&mode=control&name=my-box&expires=1767225600"
        );
        let art = render(&uri, 200).unwrap();
        assert_eq!(decode(&art), uri);
        let lite = "jonggrang://pair?v=1&lite=1&host=8a1f0d6c3b2e4f5a6b7c8d9e0f1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c&addr=192.168.1.5:7394&ws=ws://192.168.1.5:7394/jonggrang-lite/1&code=ABCD-EFGH&mode=control";
        assert_eq!(decode(&render(lite, 200).unwrap()), lite);
    }

    #[test]
    fn tunnel_pair_qr_falls_back_to_low_ecc_then_refuses() {
        let uri = format!(
            "jonggrang://pair?v=1&ticket=jgt1{}&code=ABCD-EFGH",
            "b".repeat(330)
        );
        let m = render(&uri, 200).unwrap();
        let mw = m
            .lines()
            .next()
            .unwrap()
            .replace(ON, "")
            .replace(OFF, "")
            .chars()
            .count();
        // Narrower than the medium code: low error correction, still readable.
        let l = render(&uri, mw - 1).unwrap();
        let lw = l
            .lines()
            .next()
            .unwrap()
            .replace(ON, "")
            .replace(OFF, "")
            .chars()
            .count();
        assert!(lw < mw, "{lw} < {mw}");
        assert_eq!(decode(&l), uri);
        assert_eq!(render(&uri, lw - 1), Err(lw));
    }
}
