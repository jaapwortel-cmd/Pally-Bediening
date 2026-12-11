//! Documents, Office and GoldWave (Jaap's wish, 7 Dec 2026).
//! [W01] create_document: create a file yourself, without needing a program for it:
//!       text (.txt, .md, .csv, .html), Word (.docx), Excel (.xlsx), PDF (.pdf) and RTF (.rtf).
//!       Wherever you want: Documents, Desktop, an external drive, Dropbox, pCloud, OneDrive, ...
//! [W02] word and excel: control real Word or Excel (via COM, with a fixed PowerShell script; the text and the
//!       path go through environment variables, so never as code): new, open, write text, read, save as
//!       .docx, .pdf, .txt, ...
//! [W03] goldwave: control GoldWave with the shortcuts from the GoldWave manual (goldwave.com/help/desktop,
//!       read on 7 Dec 2026): Ctrl+N new, Ctrl+O open, Ctrl+F9 record, Ctrl+F8 stop recording,
//!       Ctrl+F7 pause while recording, Shift+E set selection (time as 1:23:45.678), Ctrl+C copy,
//!       Ctrl+P paste into a new file, Ctrl+S save, Edit > Copy To = save selection as a file.
//!       The keys are in goldwave.txt in the program folder (%APPDATA%\Pally Bediening); Jaap can change them
//!       (just like in GoldWave itself, Options | Keyboard). All effects: through the menu ("menu" action).

use crate::basis::{self, kort, t};
use crate::computer::{self, Actie, Gegevens, Risico, Uitkomst};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn voeg(l: &mut Vec<Actie>) {
    use Risico::*;
    l.push(Actie { naam: "create_document", uitleg: "Create a new file with text, without opening a program: text (.txt, .md, .csv, .html), Word (.docx), Excel (.xlsx), PDF (.pdf) or RTF (.rtf), chosen by the extension of the path. It can be saved anywhere: Documents, Desktop, an external disk, Dropbox, pCloud, OneDrive, ... {\"path\": file, \"text\": the text; in .docx/.pdf/.rtf a line starting with \"# \" is a heading and \"## \" a smaller heading, \"title\": optional title on top, \"rows\": optional for .xlsx/.csv: [[\"Name\", \"Age\"], [\"Marie\", 40]], \"open\": optional true to open it afterwards, \"overwrite\": optional true}", risico: Wijzigen,
        beschrijf: |g| t("Een bestand maken: ", "Create a file: ") + &g.s("path"), doe: maak_document });
    l.push(Actie { naam: "word", uitleg: "Operate Microsoft Word itself (visible on the screen). {\"do\": \"new\" (new document, optional \"text\"), \"open\" (\"path\"), \"write\" (\"text\" at the cursor; new lines become paragraphs), \"read\" (text of the document), \"save\", \"save_as\" (\"path\"; .docx, .doc, .pdf, .txt, .rtf, .odt, .html by extension), \"close\", \"list\" (open documents)}. Prefer this over typing keys in Word.", risico: Wijzigen,
        beschrijf: |g| office_tekst("Word", g), doe: |g| office("Word", g) });
    l.push(Actie { naam: "excel", uitleg: "Operate Microsoft Excel itself (visible on the screen). {\"do\": \"new\", \"open\" (\"path\"), \"set_cells\" (\"cells\": {\"A1\": \"Name\", \"B2\": 12, \"C2\": \"=SUM(B1:B2)\"}, optional \"sheet\"), \"read\" (used cells of a sheet), \"save\", \"save_as\" (\"path\"; .xlsx, .xls, .csv, .pdf), \"close\", \"list\"}", risico: Wijzigen,
        beschrijf: |g| office_tekst("Excel", g), doe: |g| office("Excel", g) });
    l.push(Actie { naam: "goldwave", uitleg: GOLDWAVE_UITLEG, risico: Wijzigen, beschrijf: goldwave_tekst, doe: goldwave });
}

// ---------------------------------------------------------------- [W01] create documents yourself

fn xml(s: &str) -> String {
    s.chars()
        .filter(|&c| c == '\t' || c == '\n' || c >= ' ')
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Lines: (level, text). Level 0 = plain, 1 = "# ", 2 = "## ", 9 = title.
fn regels(titel: &str, tekst: &str) -> Vec<(u8, String)> {
    let mut uit = vec![];
    if !titel.trim().is_empty() {
        uit.push((9, titel.trim().to_string()));
    }
    for r in tekst.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        if let Some(x) = r.strip_prefix("## ") {
            uit.push((2, x.trim().to_string()));
        } else if let Some(x) = r.strip_prefix("# ") {
            uit.push((1, x.trim().to_string()));
        } else {
            uit.push((0, r.to_string()));
        }
    }
    uit
}

fn rijen(g: &Gegevens) -> Vec<Vec<String>> {
    if let Some(serde_json::Value::Array(a)) = g.ruw("rows") {
        return a
            .iter()
            .map(|r| match r {
                serde_json::Value::Array(c) => c.iter().map(|v| match v {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Null => String::new(),
                    v => v.to_string(),
                }).collect(),
                v => vec![v.as_str().map(|s| s.to_string()).unwrap_or_else(|| v.to_string())],
            })
            .collect();
    }
    g.s("text")
        .replace("\r\n", "\n")
        .lines()
        .map(|r| if r.contains('\t') { r.split('\t').map(|s| s.to_string()).collect() } else { r.split(';').map(|s| s.trim().to_string()).collect() })
        .collect()
}

fn maak_document(g: &Gegevens) -> Uitkomst {
    let p = computer::pad(&g.s("path"))?;
    if p.exists() && !g.b("overwrite") {
        return Err(format!("{} already exists. Use another name, or give \"overwrite\": true.", p.display()));
    }
    if let Some(m) = p.parent() {
        std::fs::create_dir_all(m).map_err(|e| format!("The folder {} cannot be made: {}", m.display(), e))?;
    }
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let tekst = g.s("text");
    let titel = g.s("title");
    let inhoud: Vec<u8> = match ext.as_str() {
        "docx" => docx(&regels(&titel, &tekst))?,
        "xlsx" => xlsx(&rijen(g))?,
        "pdf" => pdf(&regels(&titel, &tekst)),
        "rtf" => rtf(&regels(&titel, &tekst)).into_bytes(),
        "csv" => {
            let mut s = String::from("\u{feff}");
            for r in rijen(g) {
                s.push_str(&r.iter().map(|c| if c.contains([';', '"', '\n']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.clone() }).collect::<Vec<_>>().join(";"));
                s.push_str("\r\n");
            }
            s.into_bytes()
        }
        "html" | "htm" => {
            let mut s = format!("<!DOCTYPE html>\n<html lang=\"{}\"><head><meta charset=\"utf-8\"><title>{}</title></head><body>\n", basis::taalcode(), xml(if titel.is_empty() { "Document" } else { &titel }));
            for (n, r) in regels(&titel, &tekst) {
                let tag = match n {
                    9 => "h1",
                    1 => if titel.is_empty() { "h1" } else { "h2" },
                    2 => if titel.is_empty() { "h2" } else { "h3" },
                    _ => "p",
                };
                if tag == "p" && r.trim().is_empty() {
                    continue;
                }
                s.push_str(&format!("<{}>{}</{}>\n", tag, xml(&r), tag));
            }
            s.push_str("</body></html>\n");
            s.into_bytes()
        }
        _ => {
            let mut s = String::from("\u{feff}");
            if !titel.is_empty() {
                s.push_str(&titel);
                s.push_str("\r\n\r\n");
            }
            s.push_str(&tekst.replace("\r\n", "\n").replace('\n', "\r\n"));
            s.into_bytes()
        }
    };
    if p.exists() {
        crate::extra::bewaar_voor_overschrijven(&p);
    } else {
        crate::extra::onthoud(crate::extra::Stap::Gemaakt(p.clone()));
    }
    std::fs::write(&p, inhoud).map_err(|e| format!("Could not write {}: {}", p.display(), e))?;
    let mut r = format!("Created {} ({}).", p.display(), computer::grootte(std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0)));
    if g.b("open") {
        computer::shell_start(&p.display().to_string(), "")?;
        r.push_str(" Opened it.");
    }
    Ok(r)
}

fn zip_maak(delen: &[(&str, String)]) -> Result<Vec<u8>, String> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opties = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (naam, inhoud) in delen {
        z.start_file(*naam, opties).map_err(|e| e.to_string())?;
        z.write_all(inhoud.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

fn docx(r: &[(u8, String)]) -> Result<Vec<u8>, String> {
    let mut lijf = String::new();
    for (n, tekst) in r {
        let stijl = match n {
            9 => "<w:pPr><w:pStyle w:val=\"Title\"/></w:pPr>",
            1 => "<w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr>",
            2 => "<w:pPr><w:pStyle w:val=\"Heading2\"/></w:pPr>",
            _ => "",
        };
        let mut runs = String::new();
        for (i, stuk) in tekst.split('\t').enumerate() {
            if i > 0 {
                runs.push_str("<w:r><w:tab/></w:r>");
            }
            if !stuk.is_empty() {
                runs.push_str(&format!("<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>", xml(stuk)));
            }
        }
        lijf.push_str(&format!("<w:p>{}{}</w:p>", stijl, runs));
    }
    let taal = if basis::engels() { "en-GB" } else { "nl-NL" };
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1417\" w:right=\"1417\" w:bottom=\"1417\" w:left=\"1417\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>",
        lijf
    );
    let kop = |id: &str, naam: &str, grootte: u32, niveau: Option<u32>| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{}\"><w:name w:val=\"{}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before=\"240\" w:after=\"120\"/>{}</w:pPr><w:rPr><w:b/><w:sz w:val=\"{}\"/></w:rPr></w:style>",
            id,
            naam,
            niveau.map(|n| format!("<w:outlineLvl w:val=\"{}\"/>", n)).unwrap_or_default(),
            grootte
        )
    };
    let stijlen = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Calibri\"/><w:sz w:val=\"24\"/><w:lang w:val=\"{}\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>{}{}{}</w:styles>",
        taal,
        kop("Title", "Title", 48, None),
        kop("Heading1", "heading 1", 36, Some(0)),
        kop("Heading2", "heading 2", 28, Some(1))
    );
    zip_maak(&[
        ("[Content_Types].xml", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>".into()),
        ("_rels/.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>".into()),
        ("word/_rels/document.xml.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>".into()),
        ("word/document.xml", document),
        ("word/styles.xml", stijlen),
    ])
}

fn kolom(mut n: usize) -> String {
    let mut s = String::new();
    n += 1;
    while n > 0 {
        let r = (n - 1) % 26;
        s.insert(0, (b'A' + r as u8) as char);
        n = (n - 1) / 26;
    }
    s
}

fn xlsx(rijen: &[Vec<String>]) -> Result<Vec<u8>, String> {
    let mut data = String::new();
    for (i, r) in rijen.iter().enumerate() {
        data.push_str(&format!("<row r=\"{}\">", i + 1));
        for (j, c) in r.iter().enumerate() {
            let cel = format!("{}{}", kolom(j), i + 1);
            let c = c.trim();
            if c.is_empty() {
                continue;
            }
            if let Some(f) = c.strip_prefix('=') {
                data.push_str(&format!("<c r=\"{}\"><f>{}</f></c>", cel, xml(f)));
            } else if c.parse::<f64>().is_ok() && !c.starts_with('0') || c == "0" || c.starts_with("0.") {
                data.push_str(&format!("<c r=\"{}\"><v>{}</v></c>", cel, c));
            } else {
                data.push_str(&format!("<c r=\"{}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>", cel, xml(c)));
            }
        }
        data.push_str("</row>");
    }
    let blad = if basis::engels() { "Sheet1" } else { "Blad1" };
    zip_maak(&[
        ("[Content_Types].xml", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/></Types>".into()),
        ("_rels/.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>".into()),
        ("xl/_rels/workbook.xml.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>".into()),
        ("xl/workbook.xml", format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"{}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>", blad)),
        ("xl/worksheets/sheet1.xml", format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{}</sheetData></worksheet>", data)),
    ])
}

fn rtf(r: &[(u8, String)]) -> String {
    let mut s = String::from("{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl{\\f0 Calibri;}}\\f0\\fs24\n");
    for (n, tekst) in r {
        let mut esc = String::new();
        for c in tekst.chars() {
            match c {
                '\\' | '{' | '}' => {
                    esc.push('\\');
                    esc.push(c);
                }
                '\t' => esc.push_str("\\tab "),
                c if (c as u32) < 128 => esc.push(c),
                c => {
                    let mut b = [0u16; 2];
                    for u in c.encode_utf16(&mut b) {
                        esc.push_str(&format!("\\u{}?", *u as i16));
                    }
                }
            }
        }
        match n {
            9 => s.push_str(&format!("{{\\pard\\b\\fs40 {}\\par}}\n", esc)),
            1 => s.push_str(&format!("{{\\pard\\b\\fs32 {}\\par}}\n", esc)),
            2 => s.push_str(&format!("{{\\pard\\b\\fs28 {}\\par}}\n", esc)),
            _ => s.push_str(&format!("{{\\pard {}\\par}}\n", esc)),
        }
    }
    s.push('}');
    s
}

/// Map a character to Windows-1252 (the standard PDF letters). Unknown = ?
fn cp1252(c: char) -> u8 {
    let u = c as u32;
    if u < 0x80 || (0xA0..=0xFF).contains(&u) {
        return u as u8;
    }
    match c {
        '€' => 0x80,
        '‚' => 0x82,
        'ƒ' => 0x83,
        '„' => 0x84,
        '…' => 0x85,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '™' => 0x99,
        'Š' => 0x8A,
        'š' => 0x9A,
        'Œ' => 0x8C,
        'œ' => 0x9C,
        'Ž' => 0x8E,
        'ž' => 0x9E,
        'Ÿ' => 0x9F,
        _ => b'?',
    }
}

/// A simple PDF (A4, Helvetica), with headings and automatic line wrapping.
fn pdf(r: &[(u8, String)]) -> Vec<u8> {
    // Width per character (Helvetica, approx.): narrow, normal, wide.
    fn breedte(c: char, grootte: f32) -> f32 {
        let w = match c {
            'i' | 'j' | 'l' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | ' ' => 0.28,
            'f' | 't' | 'r' | 'I' | '(' | ')' | '[' | ']' | '-' => 0.35,
            'm' | 'w' | 'M' | 'W' | '@' => 0.85,
            c if c.is_uppercase() => 0.68,
            _ => 0.55,
        };
        w * grootte
    }
    let breed = 595.0 - 2.0 * 64.0;
    let mut paginas: Vec<String> = vec![];
    let mut huidig = String::new();
    let mut y = 842.0 - 72.0;
    let mut nieuwe_pagina = |huidig: &mut String, y: &mut f32, paginas: &mut Vec<String>| {
        paginas.push(std::mem::take(huidig));
        *y = 842.0 - 72.0;
    };
    for (n, tekst) in r {
        let (grootte, vet, voor) = match n {
            9 => (22.0, true, 6.0),
            1 => (17.0, true, 10.0),
            2 => (14.0, true, 8.0),
            _ => (11.0, false, 0.0),
        };
        let regel_h = grootte * 1.35;
        y -= voor;
        // Wrap on words
        let mut stukken: Vec<String> = vec![];
        let mut rij = String::new();
        let mut w = 0.0;
        for woord in tekst.replace('\t', "    ").split(' ') {
            let ww: f32 = woord.chars().map(|c| breedte(c, grootte)).sum();
            let spatie = breedte(' ', grootte);
            if !rij.is_empty() && w + spatie + ww > breed {
                stukken.push(std::mem::take(&mut rij));
                w = 0.0;
            }
            if !rij.is_empty() {
                rij.push(' ');
                w += spatie;
            }
            rij.push_str(woord);
            w += ww;
        }
        stukken.push(rij);
        for s in stukken {
            if y - regel_h < 64.0 {
                nieuwe_pagina(&mut huidig, &mut y, &mut paginas);
            }
            y -= regel_h;
            let mut esc = String::new();
            for c in s.chars() {
                let b = cp1252(c);
                match b {
                    b'(' | b')' | b'\\' => {
                        esc.push('\\');
                        esc.push(b as char);
                    }
                    32..=126 => esc.push(b as char),
                    _ => esc.push_str(&format!("\\{:03o}", b)),
                }
            }
            huidig.push_str(&format!("BT /{} {} Tf 64 {:.1} Td ({}) Tj ET\n", if vet { "F2" } else { "F1" }, grootte, y, esc));
        }
        if *n != 0 {
            y -= 4.0;
        }
    }
    paginas.push(huidig);
    // The objects
    let mut obj: Vec<String> = vec![];
    obj.push("<< /Type /Catalog /Pages 2 0 R >>".into()); // 1
    let n = paginas.len();
    let kinderen: Vec<String> = (0..n).map(|i| format!("{} 0 R", 5 + i * 2)).collect();
    obj.push(format!("<< /Type /Pages /Kids [{}] /Count {} >>", kinderen.join(" "), n)); // 2
    obj.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into()); // 3
    obj.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".into()); // 4
    for (i, p) in paginas.iter().enumerate() {
        obj.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>", 6 + i * 2));
        obj.push(format!("<< /Length {} >>\nstream\n{}endstream", p.len(), p));
    }
    let mut uit: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut plekken = vec![];
    for (i, o) in obj.iter().enumerate() {
        plekken.push(uit.len());
        uit.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        // Everything inside the stream is already 7-bit ASCII (with \ooo for other characters).
        uit.extend_from_slice(o.as_bytes());
        uit.extend_from_slice(b"\nendobj\n");
    }
    let xref = uit.len();
    uit.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", obj.len() + 1).as_bytes());
    for p in plekken {
        uit.extend_from_slice(format!("{:010} 00000 n \n", p).as_bytes());
    }
    uit.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", obj.len() + 1, xref).as_bytes());
    uit
}

// ---------------------------------------------------------------- [W02] Word and Excel

fn office_tekst(prog: &str, g: &Gegevens) -> String {
    let doe = g.s("do").to_lowercase();
    let p = g.s("path");
    match doe.as_str() {
        "new" => format!("{}: {}", prog, t("een nieuw document maken", "make a new document")) + &if g.heeft("text") { format!(" ({})", kort(&g.s("text"), 60)) } else { String::new() },
        "open" => format!("{}: {}{}", prog, t("openen: ", "open: "), p),
        "write" => format!("{}: {}{}", prog, t("deze tekst schrijven: ", "write this text: "), kort(&g.s("text"), 80)),
        "set_cells" => format!("{}: {}", prog, t("cellen invullen", "fill in cells")),
        "read" => format!("{}: {}", prog, t("het document lezen", "read the document")),
        "save" => format!("{}: {}", prog, t("opslaan", "save")),
        "save_as" => format!("{}: {}{}", prog, t("opslaan als ", "save as "), p),
        "close" => format!("{}: {}", prog, t("het document sluiten", "close the document")),
        "list" => format!("{}: {}", prog, t("kijken welke documenten open zijn", "see which documents are open")),
        _ => format!("{}: {}", prog, doe),
    }
}

const PS_WORD: &str = r#"
$ErrorActionPreference = 'Stop'
$doe = $env:PB_DOE; $pad = $env:PB_PAD; $tekst = $env:PB_TEKST
try { $w = [Runtime.InteropServices.Marshal]::GetActiveObject('Word.Application') } catch { $w = New-Object -ComObject Word.Application }
$w.Visible = $true
function Doc { if ($w.Documents.Count -eq 0) { throw 'No document is open in Word.' }; return $w.ActiveDocument }
$t = if ($tekst) { $tekst -replace "`r`n", "`r" -replace "`n", "`r" } else { '' }
switch ($doe) {
 'new'   { $d = $w.Documents.Add(); if ($t) { $d.Content.Text = $t }; $w.Selection.EndKey(6) | Out-Null; $w.Activate(); "New document: " + $d.Name }
 'open'  { $d = $w.Documents.Open($pad); $w.Activate(); "Opened: " + $d.FullName }
 'write' { $d = Doc; $r = $w.Selection.Range; $r.Text = $t; $w.Selection.SetRange($r.End, $r.End); "Written " + $t.Length + " characters in " + $d.Name }
 'read'  { $d = Doc; $x = $d.Content.Text; if ($x.Length -gt 20000) { $x = $x.Substring(0, 20000) + ' ... (cut off)' }; "Document " + $d.FullName + ":`n" + ($x -replace "`r", "`n") }
 'save'  { $d = Doc; $d.Save(); "Saved: " + $d.FullName }
 'save_as' {
   $d = Doc; $ext = [IO.Path]::GetExtension($pad).ToLower()
   $f = switch ($ext) { '.doc' {0} '.pdf' {17} '.txt' {7} '.rtf' {6} '.odt' {23} '.html' {8} '.htm' {8} '.xps' {18} default {16} }
   $map = [IO.Path]::GetDirectoryName($pad); if ($map -and -not (Test-Path $map)) { New-Item -ItemType Directory -Path $map | Out-Null }
   $d.SaveAs2([ref]$pad, [ref]$f); "Saved as: " + $pad }
 'close' { $d = Doc; $n = $d.Name; $d.Close(0); "Closed " + $n + " (without saving changes since the last save)" }
 'list'  { if ($w.Documents.Count -eq 0) { 'No documents open.' } else { foreach ($d in $w.Documents) { '- ' + $d.FullName } } }
 default { throw '"do" must be new, open, write, read, save, save_as, close or list.' }
}
"#;

const PS_EXCEL: &str = r#"
$ErrorActionPreference = 'Stop'
$doe = $env:PB_DOE; $pad = $env:PB_PAD; $json = $env:PB_JSON; $blad = $env:PB_BLAD
try { $x = [Runtime.InteropServices.Marshal]::GetActiveObject('Excel.Application') } catch { $x = New-Object -ComObject Excel.Application }
$x.Visible = $true
function Boek { if ($x.Workbooks.Count -eq 0) { throw 'No workbook is open in Excel.' }; return $x.ActiveWorkbook }
function Blad { $b = Boek; if ($blad) { return $b.Worksheets.Item($blad) }; return $b.ActiveSheet }
switch ($doe) {
 'new'  { $b = $x.Workbooks.Add(); "New workbook: " + $b.Name }
 'open' { $b = $x.Workbooks.Open($pad); "Opened: " + $b.FullName }
 'set_cells' {
   $s = Blad; $c = $json | ConvertFrom-Json; $n = 0
   foreach ($p in $c.PSObject.Properties) { $v = [string]$p.Value; if ($v.StartsWith('=')) { $s.Range($p.Name).Formula = $v } else { $s.Range($p.Name).Value2 = $p.Value }; $n++ }
   "Filled in " + $n + " cell(s) on sheet " + $s.Name }
 'read' {
   $s = Blad; $u = $s.UsedRange; $uit = "Sheet " + $s.Name + " (" + $u.Address(0,0) + "):`n"
   foreach ($r in $u.Rows) { $cellen = @(); foreach ($c in $r.Cells) { if ($c.Text -ne '') { $cellen += ($c.Address(0,0) + '=' + $c.Text) } }; if ($cellen.Count) { $uit += ($cellen -join "`t") + "`n" }; if ($uit.Length -gt 20000) { $uit += '... (cut off)'; break } }
   $uit }
 'save' { $b = Boek; $b.Save(); "Saved: " + $b.FullName }
 'save_as' {
   $b = Boek; $ext = [IO.Path]::GetExtension($pad).ToLower()
   $map = [IO.Path]::GetDirectoryName($pad); if ($map -and -not (Test-Path $map)) { New-Item -ItemType Directory -Path $map | Out-Null }
   $x.DisplayAlerts = $false
   try { if ($ext -eq '.pdf') { $b.ExportAsFixedFormat(0, $pad) } else { $f = switch ($ext) { '.xls' {56} '.csv' {6} '.ods' {60} default {51} }; $b.SaveAs($pad, $f) } } finally { $x.DisplayAlerts = $true }
   "Saved as: " + $pad }
 'close' { $b = Boek; $n = $b.Name; $b.Close($false); "Closed " + $n + " (without saving changes since the last save)" }
 'list'  { if ($x.Workbooks.Count -eq 0) { 'No workbooks open.' } else { foreach ($b in $x.Workbooks) { '- ' + $b.FullName } } }
 default { throw '"do" must be new, open, set_cells, read, save, save_as, close or list.' }
}
"#;

fn office(prog: &str, g: &Gegevens) -> Uitkomst {
    let doe = g.s("do").to_lowercase();
    let pad = if g.heeft("path") { computer::pad(&g.s("path"))?.display().to_string() } else { String::new() };
    if matches!(doe.as_str(), "open" | "save_as") && pad.is_empty() {
        return Err("Give \"path\".".into());
    }
    if doe == "open" && !Path::new(&pad).exists() {
        return Err(format!("Not found: {}", pad));
    }
    let cellen = match g.ruw("cells") {
        Some(v) if v.is_object() => v.to_string(),
        Some(serde_json::Value::String(s)) => s.clone(),
        _ => "{}".into(),
    };
    let tekst = g.s("text");
    let blad = g.s("sheet");
    let script = if prog == "Word" { PS_WORD } else { PS_EXCEL };
    let r = computer::powershell(script, &[("PB_DOE", doe.as_str()), ("PB_PAD", pad.as_str()), ("PB_TEKST", tekst.as_str()), ("PB_JSON", cellen.as_str()), ("PB_BLAD", blad.as_str())], 120)?;
    // Output starts with "Exit code N."; a PowerShell error is under "Errors:".
    let (kop, rest) = r.split_once('\n').unwrap_or((&r, ""));
    if kop.trim() != "Exit code 0." {
        if r.contains("80040154") || r.contains("Retrieving the COM class factory") {
            return Err(format!("{} is not installed on this computer. Use create_document to make the file without {}.", prog, prog));
        }
        let fout = r.split("Errors:").nth(1).unwrap_or(rest).lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
        return Err(format!("{} could not do this: {}", prog, fout));
    }
    Ok(rest.trim().to_string())
}

// ---------------------------------------------------------------- [W03] GoldWave

const GOLDWAVE_UITLEG: &str = "Operate GoldWave (audio editor), using its own keyboard shortcuts. {\"do\": \
\"start\" (start GoldWave or bring it to the front), \"new\" (Ctrl+N: the New Sound window opens; read_window, then fill it in and press enter), \
\"open\" (\"path\": open an audio file in GoldWave), \"record\" (Ctrl+F9), \"stop_record\" (Ctrl+F8), \"pause_record\" (Ctrl+F7), \
\"play\" (F4), \"stop\" (F8), \"play_selection\" (Ctrl+[), \
\"select\" (\"start\" and \"end\" as seconds like 83.25 or time like 1:23.250 or 0:01:23.250; precise to thousandths of a second; Shift+E Set Selection window), \
\"select_all\" (Ctrl+A), \"copy\" (Ctrl+C), \"cut\" (Ctrl+X), \"delete\" (Del), \"trim\" (Ctrl+T, keep only the selection), \
\"paste\" (Ctrl+V at the start marker), \"paste_new\" (Ctrl+P, clipboard into a new sound), \"undo\" (Ctrl+Z), \"redo\" (Ctrl+Y), \
\"save\" (Ctrl+S), \"save_as\" (\"path\": File > Save As, fills in the file name; the type follows the extension .wav .mp3 .flac ...), \
\"save_selection_as\" (\"path\": Edit > Copy To, saves only the selection), \"keys\" (\"keys\": any other GoldWave shortcut), \
MIXING (copy the other sound to the clipboard first with select_all + copy in its window): \
\"mix\" (Ctrl+M: mixes the clipboard into the current sound AT THE FINISH MARKER / cursor: 0.00 of the clipboard lands exactly on the finish marker, never at the start of the file; after mixing the big file is ALWAYS saved as WAV (same name and folder, .wav; \"save\": false only if the user asks not to save); \"from\": \"start\" to use the start marker instead; \"at\": optional extra seconds after that point, precise to thousandths; \"volume_db\": optional, 0 = full, -6 = half, -12 for background music under a voice), \
\"crossfade\" (Ctrl+D: crossfades the clipboard with the selection, use select_all first to put the next song after the whole sound; \"duration\": seconds of overlap), \
\"paste_begin\" (Ctrl+B), \"paste_end\" (Ctrl+E: put the clipboard after the end, for a jingle between songs), \"paste_finish\" (Ctrl+F), \"overwrite\" (Ctrl+K), \"replace\" (Ctrl+R), \
\"insert_silence\" (\"duration\": seconds), \"fade_in\" / \"fade_out\" (on the selection; \"volume_db\": start or end volume, default -160 = silence), \
\"change_volume\" (\"volume_db\"), \"maximize\" (normalize; \"volume_db\" default -1), \"loudness\" (opens the window: read_window), \"trim_silence\" (Ctrl+Backspace), \
\"cue\" (Q: cue point at the start marker), \"next_cue\", \"previous_cue\", \"merge_files\" (Tools > File Merger: joins whole files one after another; then read_window). \
\"mix_sequence\" (mixes a whole numbered series (01, 02, 03 ...) in one go into the big file: first joins them sample-exact one after another, no gaps and no overlap, in number order, then mixes the result at the finish marker / cursor of the big file and saves the big file as WAV. \"folder\": the folder with the files (best), or \"files\": list of paths; without both it takes the sound windows already open in GoldWave; \"target\": name of the big file (default: the window in front now); \"volume_db\": optional). Use this when the user asks to mix a series of files in. \
To mix a list of songs and jingles in a row WITH crossfades: open the first song; for each next file: open it, select_all, copy, focus the first sound window (menu Window in GoldWave), select_all, then crossfade (songs) or paste_end (jingle). \
To put music under speech: copy the music, go to the speech sound, select from where the music must start, then mix with volume_db -12 (or lower). Listen with play_selection to check}. \
For all effects and other commands (Effect > Volume > Fade In, Effect > Filter > Noise Reduction, ...) use the command menu with window GoldWave, then read_window to fill in the effect window. \
After save_as or new, use read_window: GoldWave may ask a question (overwrite, attributes).";

fn goldwave_tekst(g: &Gegevens) -> String {
    let doe = g.s("do").to_lowercase();
    let p = g.s("path");
    let wat = match doe.as_str() {
        "start" => t("starten", "start"),
        "new" => t("een nieuw bestand maken (Ctrl+N)", "make a new file (Ctrl+N)"),
        "open" => t("openen: ", "open: ") + &p,
        "record" => t("opnemen (Ctrl+F9)", "record (Ctrl+F9)"),
        "stop_record" => t("stoppen met opnemen (Ctrl+F8)", "stop recording (Ctrl+F8)"),
        "pause_record" => t("opnemen pauzeren (Ctrl+F7)", "pause recording (Ctrl+F7)"),
        "play" => t("afspelen", "play"),
        "stop" => t("stoppen met afspelen", "stop playing"),
        "play_selection" => t("de selectie afspelen", "play the selection"),
        "select" => t("selecteren van ", "select from ") + &g.s("start") + &t(" tot ", " to ") + &g.s("end"),
        "select_all" => t("alles selecteren", "select all"),
        "copy" => t("kopiëren", "copy"),
        "cut" => t("knippen", "cut"),
        "delete" => t("de selectie verwijderen", "delete the selection"),
        "trim" => t("alles buiten de selectie weghalen", "trim to the selection"),
        "paste" => t("plakken", "paste"),
        "paste_new" => t("plakken in een nieuw bestand (Ctrl+P)", "paste into a new file (Ctrl+P)"),
        "undo" => t("ongedaan maken", "undo"),
        "redo" => t("opnieuw", "redo"),
        "save" => t("opslaan", "save"),
        "save_as" => t("opslaan als ", "save as ") + &p,
        "save_selection_as" => t("de selectie opslaan als ", "save the selection as ") + &p,
        "keys" => t("toetsen: ", "keys: ") + &g.s("keys"),
        "mix" => t("mixen op de eindmarkering", "mix at the finish marker"),
        "mix_sequence" => t("een hele reeks na elkaar inmixen op de eindmarkering", "mix a whole series in a row at the finish marker"),
        _ => doe.clone(),
    };
    format!("GoldWave: {}", wat)
}

/// Keys for GoldWave: defaults from the manual, adjustable in goldwave.txt.
fn goldwave_toetsen() -> std::collections::BTreeMap<String, String> {
    let standaard = [
        ("new", "ctrl+n"),
        ("open", "ctrl+o"),
        ("record", "ctrl+f9"),
        ("stop_record", "ctrl+f8"),
        ("pause_record", "ctrl+f7"),
        ("play", "f4"),
        ("stop", "f8"),
        ("play_selection", "ctrl+["),
        ("select", "shift+e"),
        ("select_all", "ctrl+a"),
        ("copy", "ctrl+c"),
        ("cut", "ctrl+x"),
        ("delete", "delete"),
        ("trim", "ctrl+t"),
        ("paste", "ctrl+v"),
        ("paste_new", "ctrl+p"),
        ("undo", "ctrl+z"),
        ("redo", "ctrl+y"),
        ("save", "ctrl+s"),
        ("save_as", "menu: File > Save As"),
        ("save_selection_as", "menu: Edit > Copy To"),
        ("mix", "ctrl+m"),
        ("crossfade", "ctrl+d"),
        ("paste_begin", "ctrl+b"),
        ("paste_end", "ctrl+e"),
        ("paste_finish", "ctrl+f"),
        ("overwrite", "ctrl+k"),
        ("replace", "ctrl+r"),
        ("trim_silence", "ctrl+backspace"),
        ("cue", "q"),
        ("next_cue", "ctrl+j"),
        ("previous_cue", "ctrl+shift+j"),
        ("fade_in", "menu: Effect > Volume > Fade In"),
        ("fade_out", "menu: Effect > Volume > Fade Out"),
        ("change_volume", "menu: Effect > Volume > Change Volume"),
        ("maximize", "menu: Effect > Volume > Maximize Volume"),
        ("loudness", "menu: Effect > Volume > Loudness"),
        ("insert_silence", "menu: Edit > Insert Silence"),
        ("merge_files", "menu: Tools > File Merger"),
        ("close", "menu: File > Close"),
        ("window_menu", "Window"),
    ];
    let mut m: std::collections::BTreeMap<String, String> = standaard.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let pad = basis::eigen_map().join("goldwave.txt");
    match std::fs::read_to_string(&pad) {
        Ok(s) => {
            for r in s.trim_start_matches('\u{feff}').lines() {
                let r = r.trim();
                if r.starts_with('#') {
                    continue;
                }
                if let Some((a, b)) = r.split_once('=') {
                    m.insert(a.trim().to_lowercase(), b.trim().to_string());
                }
            }
        }
        Err(_) => {
            let mut s = String::from("\u{feff}# Pally Bediening: de toetsen voor GoldWave. Pas ze aan als je in GoldWave (Options, Keyboard) andere toetsen hebt.\r\n# Pally Bediening: the keys for GoldWave. Change them if you use other keys in GoldWave (Options, Keyboard).\r\n# \"menu: Edit > Copy To\" = kies in het menu / choose from the menu.\r\n");
            for (a, b) in &standaard {
                s.push_str(&format!("{} = {}\r\n", a, b));
            }
            let _ = std::fs::write(&pad, s);
        }
    }
    m
}

/// Seconds or a time (1:23.250, 0:01:23.250) to GoldWave time h:mm:ss.ttt.
pub fn gw_tijd(s: &str) -> Result<String, String> {
    let s = s.trim().replace(',', ".");
    if s.is_empty() {
        return Err("Give \"start\" and \"end\".".into());
    }
    let delen: Vec<&str> = s.split(':').collect();
    let mut sec = 0.0f64;
    for d in &delen {
        let v: f64 = d.trim().parse().map_err(|_| format!("\"{}\" is not a time. Use seconds (83.25) or 1:23.250.", s))?;
        sec = sec * 60.0 + v;
    }
    if sec < 0.0 {
        return Err("A time cannot be negative.".into());
    }
    let ms = (sec * 1000.0).round() as u64;
    Ok(format!("{}:{:02}:{:02}.{:03}", ms / 3_600_000, (ms / 60_000) % 60, (ms / 1000) % 60, ms % 1000))
}

fn goldwave_venster() -> Option<windows::Win32::Foundation::HWND> {
    computer::alle_vensters().into_iter().find(|&h| computer::proces_naam(computer::proces_van(h)).eq_ignore_ascii_case("goldwave"))
}

fn wacht_op_goldwave(seconden: u64) -> Option<windows::Win32::Foundation::HWND> {
    for _ in 0..seconden * 4 {
        if let Some(h) = goldwave_venster() {
            return Some(h);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    None
}

fn goldwave_exe() -> Result<std::path::PathBuf, String> {
    computer::vind_exe("GoldWave").ok_or_else(|| "GoldWave was not found on this computer. Use list_programs to check the name.".to_string())
}

/// The window that is currently in front (a GoldWave dialog, such as Set Selection or Save As).
fn voorop() -> windows::Win32::Foundation::HWND {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
}

fn wacht_op_dialoog(hoofd: windows::Win32::Foundation::HWND) -> Option<windows::Win32::Foundation::HWND> {
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(150));
        let v = voorop();
        if v != hoofd && computer::proces_naam(computer::proces_van(v)).eq_ignore_ascii_case("goldwave") {
            return Some(v);
        }
    }
    None
}

fn voer_uit(h: windows::Win32::Foundation::HWND, wat: &str) -> Result<(), String> {
    if let Some(m) = wat.strip_prefix("menu:") {
        let stappen: Vec<String> = m.split('>').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        crate::uia::menu_pad(h, &stappen)?;
        return Ok(());
    }
    computer::zet_voor(h);
    computer::druk(wat)
}

/// Fill in a file name in the Save As window and press Enter.
fn vul_bestandsnaam(dialoog: windows::Win32::Foundation::HWND, pad: &Path) -> Result<String, String> {
    if let Some(m) = pad.parent() {
        std::fs::create_dir_all(m).map_err(|e| e.to_string())?;
    }
    let p = pad.display().to_string();
    crate::uia::vul_veld(dialoog, &["File name", "Bestandsnaam", "Filename", "Naam"], &p)?;
    std::thread::sleep(Duration::from_millis(200));
    computer::zet_voor(dialoog);
    computer::druk_combinatie(&[0x0D]);
    std::thread::sleep(Duration::from_millis(1200));
    let nu = voorop();
    let vraag = if nu != dialoog && computer::proces_naam(computer::proces_van(nu)).eq_ignore_ascii_case("goldwave") && nu != goldwave_venster().unwrap_or_default() {
        format!(" GoldWave now shows \"{}\": use read_window (it may ask to overwrite or about attributes).", computer::titel(nu))
    } else {
        String::new()
    };
    Ok(format!("Filled in {} and pressed Enter.{}", p, vraag))
}

const GELUID_EXT: &[&str] = &["wav", "mp3", "flac", "ogg", "opus", "m4a", "aac", "aif", "aiff", "wma", "mp2", "au", "snd", "w64"];

/// The sound name from the GoldWave title ("GoldWave - [name.wav]" or "name.wav - GoldWave").
fn gw_naam(titel: &str) -> String {
    if let (Some(a), Some(b)) = (titel.find('['), titel.rfind(']')) {
        if b > a {
            return titel[a + 1..b].trim().to_string();
        }
    }
    titel.split(" - ").map(|d| d.trim()).find(|d| !d.to_lowercase().starts_with("goldwave") && !d.is_empty()).unwrap_or("").to_string()
}

/// Sort by the first number in the name (01, 2, 10 ...), then by name.
fn reeks_sleutel(naam: &str) -> (u64, String) {
    let bestand = naam.rsplit(['\\', '/']).next().unwrap_or(naam).to_lowercase();
    let cijfers: String = bestand.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
    (cijfers.parse().unwrap_or(u64::MAX), bestand)
}

/// Wait until GoldWave is done (no progress window in front anymore).
fn gw_rustig(h: windows::Win32::Foundation::HWND, seconden: u64) {
    std::thread::sleep(Duration::from_millis(500));
    for _ in 0..seconden * 4 {
        if voorop() == h {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Go to a sound window in GoldWave via the Window menu.
fn gw_naar(h: windows::Win32::Foundation::HWND, toetsen: &std::collections::BTreeMap<String, String>, naam: &str) -> Result<(), String> {
    if gw_naam(&computer::titel(h)).eq_ignore_ascii_case(naam) {
        return Ok(());
    }
    let menu = toetsen.get("window_menu").cloned().unwrap_or_else(|| "Window".into());
    crate::uia::menu_pad(h, &[menu, naam.to_string()]).map_err(|e| format!("Could not go to the sound \"{}\" through the Window menu: {}", naam, e))?;
    gw_rustig(h, 10);
    Ok(())
}

/// Mix in a whole numbered series at once (Jaap, 7 Dec 2026): first paste them exactly back to back
/// (Ctrl+E, sample-exact, no gap and no overlap), then mix the whole onto the end marker of the big file.
fn gw_reeks(g: &Gegevens, h: windows::Win32::Foundation::HWND, toetsen: &std::collections::BTreeMap<String, String>) -> Uitkomst {
    let toets = |naam: &str| toetsen.get(naam).cloned().unwrap_or_default();
    let doel = if g.s("target").is_empty() { gw_naam(&computer::titel(h)) } else { g.s("target") };
    if doel.is_empty() {
        return Err("Could not tell which sound is the big file. Give \"target\" (its name as in the GoldWave Window menu).".into());
    }
    // The files: from a folder, a list, or the windows that are already open.
    let mut paden: Vec<PathBuf> = vec![];
    if !g.s("folder").is_empty() {
        let map = computer::pad(&g.s("folder"))?;
        for e in std::fs::read_dir(&map).map_err(|e| format!("{}: {}", map.display(), e))?.flatten() {
            let p = e.path();
            let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            if p.is_file() && GELUID_EXT.contains(&ext.as_str()) {
                paden.push(p);
            }
        }
    } else if let Some(serde_json::Value::Array(l)) = g.0.get("files") {
        for v in l {
            if let Some(x) = v.as_str() {
                paden.push(computer::pad(x)?);
            }
        }
    }
    let mut namen: Vec<String> = vec![];
    if paden.is_empty() {
        let regels = crate::uia::menu_regels(h, &toets("window_menu"))?;
        let mut open: Vec<String> = regels
            .into_iter()
            .map(|r| r.replace('&', "").trim().to_string())
            .filter(|r| GELUID_EXT.iter().any(|e| r.to_lowercase().ends_with(&format!(".{}", e))))
            .collect();
        // Remove numbers that Windows itself puts on the windows (1, 2, 3 ...).
        let met_nummer = open.iter().enumerate().all(|(i, r)| r.starts_with(&format!("{} ", i + 1)));
        if met_nummer {
            open = open.iter().enumerate().map(|(i, r)| r[format!("{} ", i + 1).len()..].to_string()).collect();
        }
        namen = open.into_iter().filter(|r| !r.eq_ignore_ascii_case(&doel)).collect();
        if namen.is_empty() {
            return Err("No other sound files are open in GoldWave. Give \"folder\" with the files.".into());
        }
        namen.sort_by_key(|n| reeks_sleutel(n));
    } else {
        paden.sort_by_key(|p| reeks_sleutel(&p.display().to_string()));
    }
    let aantal = paden.len().max(namen.len());
    let lijst: Vec<String> = if paden.is_empty() { namen.clone() } else { paden.iter().map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string()).collect() };
    crate::basis::schrijf(&format!("GoldWave series: {} files into {}", aantal, doel));
    let exe = goldwave_exe();
    // Bring one file to the front and copy it entirely.
    let kopieer = |i: usize| -> Result<(), String> {
        if let Some(p) = paden.get(i) {
            let e = exe.clone()?;
            computer::shell_start(&e.display().to_string(), &format!("-same \"{}\"", p.display()))?;
            std::thread::sleep(Duration::from_millis(1200));
            gw_rustig(h, 60);
        } else {
            gw_naar(h, toetsen, &namen[i])?;
        }
        voer_uit(h, &toets("select_all"))?;
        std::thread::sleep(Duration::from_millis(300));
        voer_uit(h, &toets("copy"))?;
        gw_rustig(h, 120);
        Ok(())
    };
    let sluit = |i: usize| {
        if i < paden.len() {
            let _ = voer_uit(h, &toets("close"));
            gw_rustig(h, 10);
        }
    };
    // 1. The first file in a new window: that is where the whole series goes.
    kopieer(0)?;
    voer_uit(h, &toets("paste_new"))?;
    gw_rustig(h, 120);
    let reeks = gw_naam(&computer::titel(h));
    if reeks.is_empty() || reeks.eq_ignore_ascii_case(&lijst[0]) {
        return Err("Could not find the new GoldWave window for the series. Nothing was mixed into the big file. Use read_window.".into());
    }
    sluit(0);
    // 2. The rest exactly back to back (Paste At End).
    for i in 1..aantal {
        kopieer(i)?;
        sluit(i);
        gw_naar(h, toetsen, &reeks)?;
        voer_uit(h, &toets("paste_end"))?;
        gw_rustig(h, 120);
    }
    // 3. Copy the whole and mix onto the end marker of the big file.
    gw_naar(h, toetsen, &reeks)?;
    voer_uit(h, &toets("select_all"))?;
    std::thread::sleep(Duration::from_millis(300));
    voer_uit(h, &toets("copy"))?;
    gw_rustig(h, 120);
    gw_naar(h, toetsen, &doel)?;
    let mut m = serde_json::Map::new();
    m.insert("do".into(), "mix".into());
    if let Some(v) = g.f("volume_db") {
        m.insert("volume_db".into(), v.into());
    }
    let r = goldwave(&Gegevens(m))?;
    Ok(format!(
        "Mixed {} files into {} one after another, in this order: {}. {} The joined series is still open in GoldWave as \"{}\" (not saved; you may close it).",
        aantal, doel, lijst.join(", "), r, reeks
    ))
}

/// After mixing, always save the big file as WAV (Jaap, 7 Dec 2026). If it is already .wav: just save.
/// Otherwise: Save As, same name and folder, with .wav and the Wave type.
fn gw_opslaan_wav(h: windows::Win32::Foundation::HWND, toetsen: &std::collections::BTreeMap<String, String>) -> String {
    let naam = gw_naam(&computer::titel(h));
    if naam.to_lowercase().ends_with(".wav") {
        if voer_uit(h, toetsen.get("save").map(|s| s.as_str()).unwrap_or("ctrl+s")).is_err() {
            return " Saving did NOT work: tell the user and use read_window.".into();
        }
        std::thread::sleep(Duration::from_millis(800));
        gw_rustig(h, 120);
        if voorop() != h {
            return format!(" GoldWave asks something while saving ({}): use read_window.", computer::titel(voorop()));
        }
        return format!(" Saved as WAV ({}).", naam);
    }
    let Ok(()) = voer_uit(h, toetsen.get("save_as").map(|s| s.as_str()).unwrap_or("menu: File > Save As")) else {
        return " The Save As window did not open, so it is NOT saved as WAV yet: use read_window.".into();
    };
    let Some(d) = wacht_op_dialoog(h) else {
        return " The Save As window did not open, so it is NOT saved as WAV yet: use read_window.".into();
    };
    let velden = ["File name", "Bestandsnaam", "Filename", "Naam"];
    let huidig = crate::uia::lees_veld(d, &velden).unwrap_or_else(|| naam.clone());
    let nieuw = match huidig.rfind('.') {
        Some(i) if !huidig[i..].contains(['\\', '/']) => format!("{}.wav", &huidig[..i]),
        _ => format!("{}.wav", huidig),
    };
    let soort = crate::uia::kies_in_lijst(d, &["Save as type", "Opslaan als type", "Type"], &["wav", "wave"]);
    if crate::uia::vul_veld(d, &velden, &nieuw).is_err() {
        return format!(" The Save As window is open, but the file name could not be filled in. Use read_window: choose type Wave and name {}.", nieuw);
    }
    computer::zet_voor(d);
    computer::druk_combinatie(&[0x0D]);
    std::thread::sleep(Duration::from_millis(1200));
    gw_rustig(h, 120);
    let mut r = format!(" Saved as WAV: {}.", nieuw);
    if soort.is_err() {
        r.push_str(" (Could not choose the type Wave in the list; GoldWave used the .wav name. Check it with read_window if unsure.)");
    }
    if voorop() != h {
        r.push_str(&format!(" GoldWave asks something now ({}): use read_window.", computer::titel(voorop())));
    }
    r
}

fn goldwave(g: &Gegevens) -> Uitkomst {
    let doe = g.s("do").to_lowercase();
    let toetsen = goldwave_toetsen();
    // Start or open
    if doe == "start" || doe == "open" {
        let exe = goldwave_exe();
        if doe == "open" {
            let p = computer::pad(&g.s("path"))?;
            if !p.is_file() {
                return Err(format!("Not found: {}", p.display()));
            }
            let exe = exe?;
            // -same: in the GoldWave that is already open (manual: Command Line Parameters)
            computer::shell_start(&exe.display().to_string(), &format!("-same \"{}\"", p.display()))?;
            std::thread::sleep(Duration::from_millis(1500));
            let h = wacht_op_goldwave(20).ok_or("GoldWave did not appear within 20 seconds.")?;
            computer::zet_voor(h);
            return Ok(format!("Opened {} in GoldWave. Window: {}", p.display(), computer::titel(h)));
        }
        if let Some(h) = goldwave_venster() {
            computer::zet_voor(h);
            return Ok(format!("GoldWave was already open; now in front: {}", computer::titel(h)));
        }
        match exe {
            Ok(e) => computer::shell_start(&e.display().to_string(), "")?,
            Err(_) => {
                computer::start_programma("GoldWave", "")?;
            }
        }
        let h = wacht_op_goldwave(30).ok_or("GoldWave did not appear within 30 seconds.")?;
        std::thread::sleep(Duration::from_millis(800));
        computer::zet_voor(h);
        return Ok(format!("GoldWave started: {}", computer::titel(h)));
    }
    let h = goldwave_venster().ok_or("GoldWave is not open. Use goldwave with do start first.")?;
    match doe.as_str() {
        "keys" => {
            let k = g.s("keys");
            computer::lees_toetsen(&k)?;
            voer_uit(h, &k)?;
            std::thread::sleep(Duration::from_millis(300));
            Ok(format!("Pressed {} in GoldWave. Window now: {}", k, computer::titel(voorop())))
        }
        "select" => {
            let begin = gw_tijd(&g.s("start"))?;
            let einde = gw_tijd(&g.s("end"))?;
            voer_uit(h, toetsen.get("select").map(|s| s.as_str()).unwrap_or("shift+e"))?;
            let d = wacht_op_dialoog(h).ok_or("The Set Selection window did not open. Use menu Edit > Selection > Set, then read_window.")?;
            let r1 = crate::uia::vul_veld(d, &["Start", "Begin", "Starten"], &begin);
            let r2 = crate::uia::vul_veld(d, &["Finish", "End", "Einde", "Eind"], &einde);
            if r1.is_err() || r2.is_err() {
                return Err(format!(
                    "The Set Selection window is open, but the fields Start and Finish were not found by name. Use read_window, then set_field with start {} and finish {}, then press enter.",
                    begin, einde
                ));
            }
            computer::zet_voor(d);
            computer::druk_combinatie(&[0x0D]);
            std::thread::sleep(Duration::from_millis(400));
            Ok(format!("Selected from {} to {}.", begin, einde))
        }
        "mix" | "crossfade" | "insert_silence" | "fade_in" | "fade_out" | "change_volume" | "maximize" => {
            // Open the window and fill in the numbers yourself (names from the GoldWave manual).
            let getal = |naam: &str, standaard: Option<f64>| -> Option<String> {
                g.f(naam).or(standaard).map(|v| {
                    let s = format!("{:.3}", v);
                    s.trim_end_matches('0').trim_end_matches('.').to_string()
                })
            };
            let velden: Vec<(&[&str], Option<String>)> = match doe.as_str() {
                "mix" => vec![(&["Time where mix will begin", "Time", "Tijd"][..], getal("at", None)), (&["Volume (dB)", "Volume"][..], getal("volume_db", None))],
                "crossfade" => vec![(&["Duration (s)", "Duration", "Duur"][..], getal("duration", None))],
                "insert_silence" => vec![(&["Duration", "Duur"][..], g.s("duration").is_empty().then_some(None).unwrap_or_else(|| gw_tijd(&g.s("duration")).ok()))],
                "fade_in" => vec![(&["Initial volume (dB)", "Initial volume", "Volume"][..], getal("volume_db", Some(-160.0)))],
                "fade_out" => vec![(&["Final volume (dB)", "Final volume", "Volume"][..], getal("volume_db", Some(-160.0)))],
                "change_volume" => vec![(&["Volume (dB)", "Volume"][..], getal("volume_db", None))],
                _ => vec![(&["Maximum (dB)", "Maximum"][..], getal("volume_db", Some(-1.0)))],
            };
            // Mixing: default onto the end marker (Jaap, 7 Dec 2026). First move the start marker there,
            // then the mix starts there, which is also what GoldWave does with "Time where mix will begin" (relative or absolute).
            let mut velden = velden;
            let mut plek = String::new();
            if doe == "mix" && g.s("from").to_lowercase() != "start" {
                voer_uit(h, toetsen.get("select").map(|s| s.as_str()).unwrap_or("shift+e"))?;
                let d = wacht_op_dialoog(h).ok_or("The Set Selection window did not open, so the mix was not done (it would land in the wrong place). Use read_window.")?;
                let eind = crate::uia::lees_veld(d, &["Finish", "End", "Einde", "Eind"]);
                let Some(eind) = eind else {
                    computer::druk_combinatie(&[0x1B]);
                    return Err("Could not read the finish marker in GoldWave, so the mix was NOT done (it would land at the start). Tell the user; use read_window.".into());
                };
                let eind_t = gw_tijd(&eind)?;
                if crate::uia::vul_veld(d, &["Start", "Begin", "Starten"], &eind_t).is_err() {
                    computer::druk_combinatie(&[0x1B]);
                    return Err("Could not move the start marker to the finish marker, so the mix was NOT done. Tell the user.".into());
                }
                computer::zet_voor(d);
                computer::druk_combinatie(&[0x0D]);
                std::thread::sleep(Duration::from_millis(600));
                if voorop() != h {
                    return Err(format!("GoldWave did not accept the start marker at {} (a window is open: {}). The mix was NOT done. Use read_window.", eind_t, computer::titel(voorop())));
                }
                plek = format!(" The mix starts at the finish marker ({}).", eind_t);
            }
            let k = toetsen.get(doe.as_str()).cloned().unwrap_or_default();
            voer_uit(h, &k)?;
            let d = wacht_op_dialoog(h).ok_or(
                "The GoldWave window for this did not open. Is something selected, and is there something on the clipboard? Use read_window.",
            )?;
            if doe == "mix" {
                // "at" is added on top of what GoldWave already fills in (the start marker position or 0).
                if let Some(extra) = g.f("at") {
                    let namen: &[&str] = &["Time where mix will begin", "Time", "Tijd"];
                    let nu = crate::uia::lees_veld(d, namen).and_then(|w| gw_tijd(&w).ok()).map(|t| {
                        t.split(':').fold(0.0f64, |a, x| a * 60.0 + x.parse::<f64>().unwrap_or(0.0))
                    }).unwrap_or(0.0);
                    let v = format!("{:.3}", nu + extra);
                    velden[0].1 = Some(v.trim_end_matches('0').trim_end_matches('.').to_string());
                } else {
                    velden[0].1 = None;
                }
            }
            let mut niet = vec![];
            for (namen, waarde) in &velden {
                if let Some(w) = waarde {
                    if crate::uia::vul_veld(d, namen, w).is_err() {
                        niet.push(format!("{} = {}", namen[0], w));
                    }
                }
            }
            if !niet.is_empty() {
                return Err(format!("The GoldWave window is open, but these fields were not found by name: {}. Use read_window and set_field, then press enter.", niet.join(", ")));
            }
            computer::zet_voor(d);
            computer::druk_combinatie(&[0x0D]);
            std::thread::sleep(Duration::from_millis(800));
            let nu = voorop();
            let mut r = format!("Done in GoldWave: {}.{}", doe, plek);
            if nu != h {
                r.push_str(&format!(" A window is open now ({}): use read_window, GoldWave may ask something.", computer::titel(nu)));
            } else if doe == "mix" && g.s("save").to_lowercase() != "no" && g.0.get("save") != Some(&serde_json::Value::Bool(false)) {
                gw_rustig(h, 120);
                r.push_str(&gw_opslaan_wav(h, &toetsen));
            }
            Ok(r)
        }
        "mix_sequence" => gw_reeks(g, h, &toetsen),
        "save_as" | "save_selection_as" => {
            let p = computer::pad(&g.s("path"))?;
            if g.s("path").trim().is_empty() {
                return Err("Give \"path\".".into());
            }
            let wat = toetsen.get(doe.as_str()).cloned().unwrap_or_default();
            voer_uit(h, &wat)?;
            let d = wacht_op_dialoog(h).ok_or("The Save window did not open. Use read_window to see what GoldWave shows.")?;
            vul_bestandsnaam(d, &p)
        }
        _ => {
            let Some(k) = toetsen.get(doe.as_str()) else {
                return Err(format!("Unknown do \"{}\" for goldwave. See the list in the command description.", doe));
            };
            voer_uit(h, k)?;
            std::thread::sleep(Duration::from_millis(500));
            let nu = voorop();
            let mut r = format!("Done in GoldWave ({}). Window now: {}", k, computer::titel(nu));
            if doe == "new" || nu != h {
                r.push_str(". A window may be open: use read_window.");
            }
            Ok(r)
        }
    }
}

#[cfg(test)]
mod proef {
    #[test]
    fn tijd() {
        assert_eq!(super::gw_tijd("83.25").unwrap(), "0:01:23.250");
        assert_eq!(super::gw_tijd("1:23.5").unwrap(), "0:01:23.500");
        assert_eq!(super::gw_tijd("1:02:03,004").unwrap(), "1:02:03.004");
        assert_eq!(super::kolom(0), "A");
        assert_eq!(super::kolom(27), "AB");
    }
}
