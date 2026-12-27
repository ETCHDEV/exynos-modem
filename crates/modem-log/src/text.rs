// SPDX-License-Identifier: GPL-2.0-or-later
//! Turns log records into text.
//!
//! A record has the address of a descriptor in the `MAIN` part of the firmware
//! and the arguments. The descriptor has the format string, the source file and
//! the line, so the firmware image of the running modem is needed.

const DESC_MAGIC: &[u8] = b"DBT:";
const DESC_TEXT: usize = 16;
const DESC_LINE: usize = 20;
const DESC_FILE: usize = 24;

const TOC_ENTRY: usize = 32;
const TOC_NAME: usize = 12;

const RECORD: usize = 11;
const MAX_TEXT: usize = 1500;

pub struct Firmware {
    main: Vec<u8>,
    base: u32,
}

pub struct Line {
    pub time_ms: u32,
    pub source: String,
    pub text: String,
}

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

fn is_text(b: &[u8]) -> bool {
    let good = b
        .iter()
        .filter(|&&c| matches!(c, 0 | b'\t' | b'\n' | b'\r' | 0x20..=0x7e))
        .count();
    good * 20 >= b.len() * 19
}

impl Firmware {
    /// Finds `MAIN` with the table of contents at the start of `modem.bin`.
    pub fn new(image: &[u8]) -> Result<Self, String> {
        let size = u32_at(image, 20).ok_or("image too short")? as usize;
        if !image.starts_with(b"TOC\0") {
            return Err("no table of contents".into());
        }
        let toc = image.get(..size).ok_or("table of contents too long")?;
        let entry = toc
            .as_chunks::<TOC_ENTRY>()
            .0
            .iter()
            .find(|e| e[..TOC_NAME].starts_with(b"MAIN\0"))
            .ok_or("no MAIN part")?;
        let field = |off| u32_at(entry, off).unwrap_or(0);
        let start = field(12) as usize;
        let end = start.checked_add(field(20) as usize).ok_or("bad size")?;
        let main = image.get(start..end).ok_or("MAIN is cut off")?.to_vec();
        Ok(Self {
            main,
            base: field(16),
        })
    }

    fn at(&self, addr: u32) -> Option<&[u8]> {
        self.main.get(addr.checked_sub(self.base)? as usize..)
    }

    fn descriptor(&self, addr: u32) -> Option<&[u8]> {
        self.at(addr).filter(|d| d.starts_with(DESC_MAGIC))
    }

    fn string(&self, addr: u32) -> Option<String> {
        let b = self.at(addr)?;
        let end = b.iter().take(MAX_TEXT).position(|&c| c == 0)?;
        Some(String::from_utf8_lossy(&b[..end]).into_owned())
    }

    /// Decodes all records of one packet, and skips what it does not know.
    pub fn lines(&self, d: &[u8]) -> Vec<Line> {
        let mut out = Vec::new();
        let mut o = 0;
        while o + RECORD <= d.len() {
            let addr = u32_at(d, o + 4).unwrap_or(0);
            let count = d[o + 10] as usize;
            let mut end = o + RECORD + 4 * count;
            let desc = match self.descriptor(addr) {
                Some(desc) if d[o + 8] == 0 && d[o + 9] == 0 && end <= d.len() => desc,
                _ => {
                    o += 1;
                    continue;
                }
            };
            let args: Vec<u32> = d[o + RECORD..end]
                .as_chunks()
                .0
                .iter()
                .map(|a| u32::from_le_bytes(*a))
                .collect();
            let mut text = None;
            if count == 0 {
                if let Some(len) = u32_at(d, end).map(|l| l as usize) {
                    if (2..=MAX_TEXT).contains(&len) {
                        if let Some(b) = d.get(end + 4..end + 4 + len).filter(|b| is_text(b)) {
                            let b = b.split(|&c| c == 0).next().unwrap_or(b);
                            text = Some(String::from_utf8_lossy(b).into_owned());
                            end += 4 + len;
                        }
                    }
                }
            }
            let text = text.unwrap_or_else(|| {
                let f = u32_at(desc, DESC_TEXT).and_then(|a| self.string(a));
                self.format(&f.unwrap_or_default(), &args)
            });
            let file = u32_at(desc, DESC_FILE).and_then(|a| self.string(a));
            let file = file.unwrap_or_else(|| "?".into());
            let name = file.rsplit('/').next().unwrap_or("?");
            out.push(Line {
                time_ms: u32_at(d, o).unwrap_or(0),
                source: format!("{}:{}", name, u32_at(desc, DESC_LINE).unwrap_or(0)),
                text: text.replace(['\r', '\n'], " ").trim().to_string(),
            });
            o = end;
        }
        out
    }

    /// A small `printf`, which leaves what it does not know as it is.
    fn format(&self, f: &str, args: &[u32]) -> String {
        let mut args = args.iter();
        let mut out = String::new();
        let mut rest = f;
        while let Some(pos) = rest.find('%') {
            out.push_str(&rest[..pos]);
            rest = &rest[pos..];
            let spec = rest[1..]
                .find(|c: char| {
                    !matches!(c, '0'..='9' | '-' | '+' | ' ' | '#' | '.' | 'l' | 'h' | 'z')
                })
                .map(|n| n + 1);
            let conv = spec.and_then(|n| rest[n..].chars().next());
            let (Some(n), Some(conv)) = (spec, conv) else {
                break;
            };
            let end = n + conv.len_utf8();
            if conv == '%' {
                out.push('%');
                rest = &rest[end..];
                continue;
            }
            let known = matches!(
                conv,
                'd' | 'i' | 'u' | 'x' | 'X' | 'p' | 'c' | 's' | 'f' | 'g' | 'e'
            );
            match args.next().filter(|_| known) {
                Some(&v) => out.push_str(&match conv {
                    'd' | 'i' => (v as i32).to_string(),
                    'u' => v.to_string(),
                    'X' => format!("{v:X}"),
                    'c' => char::from((v & 0x7f) as u8).to_string(),
                    's' => self.string(v).unwrap_or_else(|| format!("<{v:#x}>")),
                    'f' | 'g' | 'e' => f32::from_bits(v).to_string(),
                    _ => format!("{v:x}"),
                }),
                None => out.push_str(&rest[..end]),
            }
            rest = &rest[end..];
        }
        out.push_str(rest);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u32 = 0x4001_0000;

    fn firmware() -> Firmware {
        let mut main = vec![0u8; 0x200];
        main[0x10..0x1f].copy_from_slice(b"Cell %d is 0x%x");
        main[0x40..0x4a].copy_from_slice(b"../a/rrc.c");
        main[0x80..0x84].copy_from_slice(DESC_MAGIC);
        main[0x90..0x94].copy_from_slice(&(BASE + 0x10).to_le_bytes());
        main[0x94..0x98].copy_from_slice(&77u32.to_le_bytes());
        main[0x98..0x9c].copy_from_slice(&(BASE + 0x40).to_le_bytes());
        let mut image = vec![0u8; 64];
        image[..3].copy_from_slice(b"TOC");
        image[20..24].copy_from_slice(&64u32.to_le_bytes());
        image[32..36].copy_from_slice(b"MAIN");
        image[44..48].copy_from_slice(&64u32.to_le_bytes());
        image[48..52].copy_from_slice(&BASE.to_le_bytes());
        image[52..56].copy_from_slice(&(main.len() as u32).to_le_bytes());
        image.extend(main);
        Firmware::new(&image).unwrap()
    }

    fn record(time: u32, args: &[u32]) -> Vec<u8> {
        let mut r = time.to_le_bytes().to_vec();
        r.extend((BASE + 0x80).to_le_bytes());
        r.extend([0, 0, args.len() as u8]);
        args.iter().for_each(|a| r.extend(a.to_le_bytes()));
        r
    }

    #[test]
    fn arguments_go_into_the_text() {
        let mut d = record(1234, &[u32::MAX, 0xbeef]);
        d.extend([9, 9, 9]);
        d.extend(record(1300, &[2, 3]));
        let l = firmware().lines(&d);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].text, "Cell -1 is 0xbeef");
        assert_eq!(l[0].source, "rrc.c:77");
        assert_eq!((l[0].time_ms, l[1].time_ms), (1234, 1300));
    }

    #[test]
    fn a_record_can_bring_its_own_text() {
        let mut d = record(5, &[]);
        d.extend(8u32.to_le_bytes());
        d.extend(b"hello \r\n");
        let l = firmware().lines(&d);
        assert_eq!(l[0].text, "hello");
    }

    #[test]
    fn missing_arguments_and_cut_records_are_harmless() {
        let fw = firmware();
        assert_eq!(fw.lines(&record(1, &[4]))[0].text, "Cell 4 is 0x%x");
        let full = record(1, &[4, 5]);
        for n in 0..full.len() {
            assert!(fw.lines(&full[..n]).is_empty());
        }
        assert_eq!(fw.format("100%", &[]), "100%");
        assert_eq!(fw.format("%5.2q %%", &[1]), "%5.2q %");
    }

    #[test]
    fn other_files_are_refused() {
        assert!(Firmware::new(b"").is_err());
        assert!(Firmware::new(&[0; 64]).is_err());
    }
}
