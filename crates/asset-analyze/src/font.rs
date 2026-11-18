//! TTF / OTF (ttf-parser) and BMFont `.fnt` (text and binary) facts (§19.2.4). Owner: WP-41.

use serde::{Deserialize, Serialize};

use crate::limits::envelope;
use crate::{AnalysisEnvelope, AnalysisStatus, IndexFacts, Limits};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FontFacts {
    pub format: String, // "truetype" | "opentype" | "bmfont"
    pub family: Option<String>,
    pub subfamily: Option<String>,
    pub glyphs: u32,
    pub units_per_em: Option<u16>,
    /// Coverage flags: `basic-latin`, `latin-1`, `latin-ext`, `greek`, `cyrillic`, `cjk`, `digits`.
    pub coverage: Vec<String>,
    pub monospace: Option<bool>,
    /// BMFont: size, line height and page image names (untrusted).
    pub size: Option<i32>,
    pub pages: Vec<String>,
}

fn name_of(face: &ttf_parser::Face<'_>, ids: &[u16], limits: &Limits) -> Option<String> {
    for id in ids {
        for n in face.names() {
            if n.name_id == *id {
                if let Some(s) = n.to_string() {
                    let s = s.trim();
                    if !s.is_empty() {
                        return Some(crate::limits::cut(s, limits));
                    }
                }
            }
        }
    }
    None
}

/// Share of `lo..=hi` that the font maps, in 0..=1 (lookups are bounded by the range size).
fn coverage_of(lookup: &impl Fn(u32) -> bool, lo: u32, hi: u32, budget: &mut u32) -> f32 {
    let total = hi - lo + 1;
    let mut hit = 0u32;
    for cp in lo..=hi {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        if lookup(cp) {
            hit += 1;
        }
    }
    hit as f32 / total as f32
}

fn analyze_ttf(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    let Ok(face) = ttf_parser::Face::parse(bytes, 0) else {
        return crate::failed("font", crate::versions::FONT, "malformed");
    };
    let mut f = FontFacts {
        format: if face.tables().cff.is_some() || bytes.starts_with(b"OTTO") {
            "opentype"
        } else {
            "truetype"
        }
        .into(),
        family: name_of(&face, &[16, 1], limits),
        subfamily: name_of(&face, &[17, 2], limits),
        glyphs: face.number_of_glyphs() as u32,
        units_per_em: Some(face.units_per_em()),
        monospace: Some(face.is_monospaced()),
        ..Default::default()
    };
    // Unicode cmap subtables (at most 8), probed per code point: bounded by `max_glyphs`.
    let mut subs = Vec::new();
    if let Some(cmap) = face.tables().cmap {
        for st in cmap
            .subtables
            .into_iter()
            .filter(|s| s.is_unicode())
            .take(8)
        {
            subs.push(st);
        }
    }
    let lookup = |cp: u32| subs.iter().any(|st| st.glyph_index(cp).is_some());
    let mut budget = limits.max_glyphs;
    let mut flags: Vec<&str> = Vec::new();
    if coverage_of(&lookup, 0x20, 0x7E, &mut budget) >= 0.9 {
        flags.push("basic-latin");
    }
    if coverage_of(&lookup, 0xA0, 0xFF, &mut budget) >= 0.5 {
        flags.push("latin-1");
    }
    if coverage_of(&lookup, 0x100, 0x24F, &mut budget) >= 0.25 {
        flags.push("latin-ext");
    }
    if coverage_of(&lookup, 0x370, 0x3FF, &mut budget) >= 0.25 {
        flags.push("greek");
    }
    if coverage_of(&lookup, 0x400, 0x4FF, &mut budget) >= 0.25 {
        flags.push("cyrillic");
    }
    let kana = coverage_of(&lookup, 0x3040, 0x30FF, &mut budget);
    let han = coverage_of(&lookup, 0x4E00, 0x9FFF, &mut budget);
    if kana >= 0.5 || han * 20_992.0 >= 100.0 {
        flags.push("cjk");
    }
    if coverage_of(&lookup, 0x30, 0x39, &mut budget) >= 1.0 {
        flags.push("digits");
    }
    f.coverage = flags.into_iter().map(str::to_owned).collect();
    let index = IndexFacts {
        family: f.family.clone(),
        ..Default::default()
    };
    envelope(
        "font",
        crate::versions::FONT,
        AnalysisStatus::Ok,
        None,
        index,
        &f,
    )
}

fn txt_attr<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("{key}=");
    let mut from = 0;
    while let Some(i) = line[from..].find(&pat) {
        let at = from + i;
        let boundary = at == 0 || line.as_bytes()[at - 1].is_ascii_whitespace();
        if boundary {
            let v = &line[at + pat.len()..];
            return Some(if let Some(r) = v.strip_prefix('"') {
                r.split('"').next().unwrap_or("")
            } else {
                v.split_whitespace().next().unwrap_or("")
            });
        }
        from = at + pat.len();
    }
    None
}

fn analyze_bmfont_text(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    let mut f = FontFacts {
        format: "bmfont".into(),
        ..Default::default()
    };
    let mut partial = false;
    let mut trunc = false;
    let mut chars = 0u32;
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    for (n, raw) in b.split(|c| *c == b'\n').enumerate() {
        if n as u64 >= limits.max_text_lines {
            partial = true;
            break;
        }
        let line = String::from_utf8_lossy(raw);
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("info ") {
            f.family = txt_attr(rest, "face").map(|s| crate::limits::cut(s, limits));
            f.size = txt_attr(rest, "size").and_then(|s| s.parse::<i32>().ok());
        } else if let Some(rest) = line.strip_prefix("page ") {
            if let Some(file) = txt_attr(rest, "file") {
                crate::limits::push_name(&mut f.pages, file, limits, &mut trunc);
            }
        } else if line.starts_with("char ") {
            chars = chars.saturating_add(1);
        }
    }
    f.glyphs = chars;
    finish_bm(f, partial || trunc)
}

fn analyze_bmfont_xml(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    let mut f = FontFacts {
        format: "bmfont".into(),
        ..Default::default()
    };
    let mut trunc = false;
    let mut chars = 0u32;
    let (_, over) =
        crate::atlas::scan_xml(bytes, limits.max_text_lines, limits.max_name_chars, |t| {
            match t.name.as_str() {
                "info" => {
                    f.family = t.attr("face").map(|s| crate::limits::cut(s, limits));
                    f.size = t.attr("size").and_then(|s| s.parse::<i32>().ok());
                }
                "page" => {
                    if let Some(file) = t.attr("file") {
                        crate::limits::push_name(&mut f.pages, file, limits, &mut trunc);
                    }
                }
                "char" => chars = chars.saturating_add(1),
                _ => {}
            }
            true
        });
    f.glyphs = chars;
    finish_bm(f, over || trunc)
}

fn analyze_bmfont_binary(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    let mut f = FontFacts {
        format: "bmfont".into(),
        ..Default::default()
    };
    let mut trunc = false;
    let mut p = 4usize;
    let mut blocks = 0;
    while p + 5 <= bytes.len() && blocks < 16 {
        blocks += 1;
        let ty = bytes[p];
        let len =
            u32::from_le_bytes([bytes[p + 1], bytes[p + 2], bytes[p + 3], bytes[p + 4]]) as usize;
        let start = p + 5;
        let end = start.saturating_add(len).min(bytes.len());
        let data = &bytes[start..end];
        match ty {
            1 if data.len() >= 15 => {
                f.size = Some(i16::from_le_bytes([data[0], data[1]]) as i32);
                let name = data[14..].split(|c| *c == 0).next().unwrap_or(&[]);
                f.family = Some(crate::limits::cut(&String::from_utf8_lossy(name), limits));
            }
            3 => {
                for n in data.split(|c| *c == 0).filter(|n| !n.is_empty()) {
                    crate::limits::push_name(
                        &mut f.pages,
                        &String::from_utf8_lossy(n),
                        limits,
                        &mut trunc,
                    );
                    if trunc {
                        break;
                    }
                }
            }
            4 => f.glyphs = (len / 20).min(u32::MAX as usize) as u32,
            _ => {}
        }
        if end >= bytes.len() {
            break;
        }
        p = end;
    }
    finish_bm(f, trunc)
}

fn finish_bm(f: FontFacts, partial: bool) -> AnalysisEnvelope {
    let index = IndexFacts {
        family: f.family.clone(),
        ..Default::default()
    };
    let (status, reason) = if partial {
        (AnalysisStatus::Partial, Some("limit".to_owned()))
    } else {
        (AnalysisStatus::Ok, None)
    };
    envelope("font", crate::versions::FONT, status, reason, index, &f)
}

pub fn analyze_font(bytes: &[u8], ext: &str, limits: &Limits) -> AnalysisEnvelope {
    if bytes.len() as u64 > limits.max_file_bytes {
        return crate::failed("font", crate::versions::FONT, "limit:file_bytes");
    }
    // Sniff the content; the extension only breaks ties.
    if bytes.starts_with(b"BMF") && bytes.get(3) == Some(&3) {
        return analyze_bmfont_binary(bytes, limits);
    }
    let head = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    if head.starts_with(b"info ") {
        return analyze_bmfont_text(bytes, limits);
    }
    if head.starts_with(b"<") {
        return analyze_bmfont_xml(bytes, limits);
    }
    let _ = ext;
    analyze_ttf(bytes, limits)
}
