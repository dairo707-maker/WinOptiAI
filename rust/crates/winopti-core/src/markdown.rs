//! Lector de Markdown acotado para las notas de version y las guias.
//!
//! Cubre lo que usan el CHANGELOG, las notas de GitHub Releases y las guias de `docs/`:
//! titulos, parrafos, listas con niveles, citas (con listas dentro), bloques de codigo,
//! separadores, tablas simples y, dentro del texto, negrita, cursiva, codigo y enlaces.
//! Lo usan la ventana de Novedades, el actualizador y el HTML que acompana al instalador.
//! Nunca descarga nada: una imagen se muestra como su texto alternativo.

use std::fmt::Write as _;

use crate::updater::parse_semver;

/// Fragmento de texto con un mismo formato.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    /// Destino tal como venia en el Markdown; solo se abre si [`is_web_url`] lo acepta.
    pub link: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListMarker {
    Bullet,
    Number(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Paragraph(Vec<Span>),
    ListItem {
        depth: usize,
        marker: ListMarker,
        spans: Vec<Span>,
    },
    Quote(Vec<Block>),
    Code(String),
    Rule,
    Table {
        header: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
}

/// `true` solo para enlaces web completos (`https://` o `http://`); los demas se muestran como texto.
pub fn is_web_url(url: &str) -> bool {
    let low = url.trim().to_ascii_lowercase();
    let rest = low
        .strip_prefix("https://")
        .or_else(|| low.strip_prefix("http://"));
    matches!(rest, Some(r) if !r.is_empty())
        && !url
            .trim()
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
}

/// Texto plano de una lista de fragmentos.
pub fn plain_text(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

// ---------------------------------------------------------------------------
// Bloques
// ---------------------------------------------------------------------------

/// Convierte Markdown en bloques listos para dibujar o exportar.
pub fn parse(md: &str) -> Vec<Block> {
    let text = md.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = text.split('\n').map(|l| l.replace('\t', "    ")).collect();
    parse_lines(&lines)
}

fn parse_lines(lines: &[String]) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut para = String::new();
    let mut list_indents: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].as_str();
        let t = line.trim_start();
        let indent = line.len() - t.len();
        let t = t.trim_end();

        if t.is_empty() {
            flush_paragraph(&mut blocks, &mut para);
            i += 1;
            continue;
        }
        if t.starts_with("<!--") {
            flush_paragraph(&mut blocks, &mut para);
            while i < lines.len() && !lines[i].contains("-->") {
                i += 1;
            }
            i += 1;
            continue;
        }
        if let Some(fence) = fence_of(t) {
            flush_paragraph(&mut blocks, &mut para);
            let mut code: Vec<&str> = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                code.push(strip_indent(&lines[i], indent));
                i += 1;
            }
            i += 1;
            blocks.push(Block::Code(code.join("\n").trim_end().to_string()));
            continue;
        }
        if let Some((level, content)) = heading_of(t) {
            flush_paragraph(&mut blocks, &mut para);
            list_indents.clear();
            blocks.push(Block::Heading {
                level,
                spans: parse_inline(content),
            });
            i += 1;
            continue;
        }
        if is_rule(t) {
            flush_paragraph(&mut blocks, &mut para);
            list_indents.clear();
            blocks.push(Block::Rule);
            i += 1;
            continue;
        }
        if t.starts_with('>') {
            flush_paragraph(&mut blocks, &mut para);
            list_indents.clear();
            let mut inner: Vec<String> = Vec::new();
            while i < lines.len() {
                let Some(rest) = lines[i].trim_start().strip_prefix('>') else {
                    break;
                };
                inner.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
                i += 1;
            }
            blocks.push(Block::Quote(parse_lines(&inner)));
            continue;
        }
        if t.starts_with('|') && i + 1 < lines.len() && is_table_separator(&lines[i + 1]) {
            flush_paragraph(&mut blocks, &mut para);
            list_indents.clear();
            let header = split_row(t).iter().map(|c| parse_inline(c)).collect();
            let mut rows = Vec::new();
            i += 2;
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                rows.push(
                    split_row(lines[i].trim())
                        .iter()
                        .map(|c| parse_inline(c))
                        .collect(),
                );
                i += 1;
            }
            blocks.push(Block::Table { header, rows });
            continue;
        }
        if let Some((marker, offset)) = list_marker_of(t) {
            flush_paragraph(&mut blocks, &mut para);
            let depth = list_depth(&mut list_indents, indent);
            let mut text = t[offset..].trim().to_string();
            i += 1;
            // Lineas que siguen sin linea en blanco: continuan el mismo elemento.
            while i < lines.len() {
                let next = lines[i].trim();
                if next.is_empty() || starts_block(next) {
                    break;
                }
                text.push(if hard_break(&lines[i - 1]) { '\n' } else { ' ' });
                text.push_str(next);
                i += 1;
            }
            blocks.push(Block::ListItem {
                depth,
                marker,
                spans: parse_inline(&text),
            });
            continue;
        }
        if indent == 0 {
            list_indents.clear();
        }
        if !para.is_empty() {
            para.push(if hard_break(&lines[i - 1]) { '\n' } else { ' ' });
        }
        para.push_str(t);
        i += 1;
    }
    flush_paragraph(&mut blocks, &mut para);
    blocks
}

fn flush_paragraph(blocks: &mut Vec<Block>, para: &mut String) {
    if !para.trim().is_empty() {
        blocks.push(Block::Paragraph(parse_inline(para)));
    }
    para.clear();
}

fn hard_break(line: &str) -> bool {
    line.ends_with("  ")
}

fn fence_of(t: &str) -> Option<&'static str> {
    if t.starts_with("```") {
        Some("```")
    } else if t.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

fn strip_indent(line: &str, n: usize) -> &str {
    let spaces = line.len() - line.trim_start_matches(' ').len();
    &line[spaces.min(n)..]
}

fn heading_of(t: &str) -> Option<(u8, &str)> {
    let hashes = t.bytes().take_while(|&c| c == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &t[hashes..];
    if !rest.is_empty() && !rest.starts_with(' ') {
        return None;
    }
    let mut content = rest.trim();
    // Cierre opcional "## Titulo ##" (solo si va separado por un espacio).
    let without = content.trim_end_matches('#');
    if without.len() < content.len() && (without.is_empty() || without.ends_with(' ')) {
        content = without.trim_end();
    }
    Some((hashes as u8, content))
}

fn is_rule(t: &str) -> bool {
    let compact: Vec<char> = t.chars().filter(|c| !c.is_whitespace()).collect();
    compact.len() >= 3
        && ['-', '*', '_']
            .iter()
            .any(|m| compact.iter().all(|c| c == m))
}

fn list_marker_of(t: &str) -> Option<(ListMarker, usize)> {
    let b = t.as_bytes();
    if b.len() >= 2 && matches!(b[0], b'-' | b'*' | b'+') && b[1] == b' ' {
        return Some((ListMarker::Bullet, 2));
    }
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if (1..=9).contains(&digits)
        && b.len() > digits + 1
        && matches!(b[digits], b'.' | b')')
        && b[digits + 1] == b' '
    {
        let n = t[..digits].parse().unwrap_or(1);
        return Some((ListMarker::Number(n), digits + 2));
    }
    None
}

/// Nivel de un elemento de lista segun su sangria (sube de a un nivel).
fn list_depth(indents: &mut Vec<usize>, indent: usize) -> usize {
    while indents.last().is_some_and(|&top| indent < top) {
        indents.pop();
    }
    match indents.last() {
        None => indents.push(indent),
        Some(&top) if indent >= top + 2 => indents.push(indent),
        _ => {}
    }
    indents.len().saturating_sub(1).min(5)
}

fn starts_block(t: &str) -> bool {
    list_marker_of(t).is_some()
        || heading_of(t).is_some()
        || is_rule(t)
        || t.starts_with('>')
        || t.starts_with('|')
        || t.starts_with("<!--")
        || fence_of(t).is_some()
}

fn is_table_separator(line: &str) -> bool {
    let s = line.trim();
    if !s.contains('-') || !s.contains('|') {
        return false;
    }
    split_row(s).iter().all(|cell| {
        let c = cell.trim().trim_matches(':');
        !c.is_empty() && c.chars().all(|ch| ch == '-')
    })
}

fn split_row(s: &str) -> Vec<String> {
    let s = s.trim();
    let s = s.strip_prefix('|').unwrap_or(s);
    let s = s.strip_suffix('|').unwrap_or(s);
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut in_code = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cur.push('|');
                chars.next();
            }
            '`' => {
                in_code = !in_code;
                cur.push(c);
            }
            '|' if !in_code => {
                cells.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

// ---------------------------------------------------------------------------
// Texto en linea
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    link: Option<String>,
}

impl InlineStyle {
    fn span(&self, text: String, code: bool) -> Span {
        Span {
            text,
            bold: self.bold,
            italic: self.italic,
            code,
            link: self.link.clone(),
        }
    }
}

/// Convierte una linea de Markdown en fragmentos con formato.
pub fn parse_inline(text: &str) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    inline_into(&chars, &InlineStyle::default(), &mut out);
    merge_spans(out)
}

fn flush_text(out: &mut Vec<Span>, buf: &mut String, st: &InlineStyle) {
    if !buf.is_empty() {
        out.push(st.span(std::mem::take(buf), false));
    }
}

fn inline_into(chars: &[char], st: &InlineStyle, out: &mut Vec<Span>) {
    let n = chars.len();
    let mut buf = String::new();
    let mut i = 0;
    while i < n {
        let c = chars[i];
        if c == '\\' && i + 1 < n && chars[i + 1].is_ascii_punctuation() {
            buf.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '`' {
            let run = run_len(chars, i, '`');
            if let Some(close) = find_code_close(chars, i + run, run) {
                flush_text(out, &mut buf, st);
                let mut code: String = chars[i + run..close].iter().collect();
                if code.len() > 2 && code.starts_with(' ') && code.ends_with(' ') {
                    code = code[1..code.len() - 1].to_string();
                }
                out.push(st.span(code, true));
                i = close + run;
            } else {
                buf.extend(std::iter::repeat_n('`', run));
                i += run;
            }
            continue;
        }
        if c == '!' && chars.get(i + 1) == Some(&'[') {
            if let Some((label, _src, end)) = parse_link(chars, i + 1) {
                // Imagen: solo su texto alternativo, nunca se descarga.
                flush_text(out, &mut buf, st);
                let alt = InlineStyle {
                    italic: true,
                    ..st.clone()
                };
                inline_into(&label, &alt, out);
                i = end;
                continue;
            }
        }
        if c == '[' && st.link.is_none() {
            if let Some((label, url, end)) = parse_link(chars, i) {
                flush_text(out, &mut buf, st);
                let inner = InlineStyle {
                    link: (!url.is_empty()).then_some(url),
                    ..st.clone()
                };
                inline_into(&label, &inner, out);
                i = end;
                continue;
            }
        }
        if c == '<' && st.link.is_none() {
            if let Some(len) = chars[i + 1..].iter().position(|&ch| ch == '>') {
                let inner: String = chars[i + 1..i + 1 + len].iter().collect();
                if is_web_url(&inner) {
                    flush_text(out, &mut buf, st);
                    let linked = InlineStyle {
                        link: Some(inner.clone()),
                        ..st.clone()
                    };
                    out.push(linked.span(inner, false));
                    i += len + 2;
                    continue;
                }
            }
        }
        if matches!(c, 'h' | 'H')
            && st.link.is_none()
            && (i == 0 || !chars[i - 1].is_alphanumeric())
        {
            if let Some(len) = bare_url_len(chars, i) {
                flush_text(out, &mut buf, st);
                let url: String = chars[i..i + len].iter().collect();
                let linked = InlineStyle {
                    link: Some(url.clone()),
                    ..st.clone()
                };
                out.push(linked.span(url, false));
                i += len;
                continue;
            }
        }
        if c == '*' || c == '_' {
            let run = run_len(chars, i, c);
            if run <= 3 && can_open(chars, i, run, c) {
                if let Some(close) = find_emphasis_close(chars, i + run, run, c) {
                    flush_text(out, &mut buf, st);
                    let mut inner = st.clone();
                    if run != 2 {
                        inner.italic = true;
                    }
                    if run >= 2 {
                        inner.bold = true;
                    }
                    inline_into(&chars[i + run..close], &inner, out);
                    i = close + run;
                    continue;
                }
            }
            buf.extend(std::iter::repeat_n(c, run));
            i += run;
            continue;
        }
        buf.push(c);
        i += 1;
    }
    flush_text(out, &mut buf, st);
}

fn run_len(chars: &[char], i: usize, c: char) -> usize {
    chars[i..].iter().take_while(|&&ch| ch == c).count()
}

fn find_code_close(chars: &[char], from: usize, run: usize) -> Option<usize> {
    let mut j = from;
    while j < chars.len() {
        if chars[j] == '`' {
            let r = run_len(chars, j, '`');
            if r == run {
                return Some(j);
            }
            j += r;
        } else {
            j += 1;
        }
    }
    None
}

fn boundary(c: Option<char>) -> bool {
    match c {
        None => true,
        Some(ch) => ch.is_whitespace() || ch.is_ascii_punctuation() || "¡¿«»“”‘’".contains(ch),
    }
}

fn can_open(chars: &[char], i: usize, run: usize, c: char) -> bool {
    match chars.get(i + run) {
        None => false,
        Some(next) if next.is_whitespace() => false,
        // "_" dentro de una palabra (nombre_de_variable) no es cursiva.
        Some(_) if c == '_' => boundary(i.checked_sub(1).map(|p| chars[p])),
        Some(_) => true,
    }
}

fn can_close(chars: &[char], j: usize, run: usize, c: char) -> bool {
    if j == 0 || chars[j - 1].is_whitespace() {
        return false;
    }
    c != '_' || boundary(chars.get(j + run).copied())
}

fn find_emphasis_close(chars: &[char], from: usize, run: usize, c: char) -> Option<usize> {
    let mut j = from;
    while j < chars.len() {
        let ch = chars[j];
        if ch == '\\' {
            j += 2;
            continue;
        }
        if ch == '`' {
            let r = run_len(chars, j, '`');
            j = find_code_close(chars, j + r, r).map_or(j + r, |close| close + r);
            continue;
        }
        if ch == c {
            let r = run_len(chars, j, c);
            if r == run && j > from && can_close(chars, j, run, c) {
                return Some(j);
            }
            j += r;
            continue;
        }
        j += 1;
    }
    None
}

/// `[texto](destino)` que empieza en `i`: devuelve texto, destino y la posicion siguiente.
fn parse_link(chars: &[char], i: usize) -> Option<(Vec<char>, String, usize)> {
    let mut depth = 0usize;
    let mut j = i;
    let mut close = None;
    while j < chars.len() {
        match chars[j] {
            '\\' => {
                j += 2;
                continue;
            }
            '`' => {
                let r = run_len(chars, j, '`');
                j = find_code_close(chars, j + r, r).map_or(j + r, |c| c + r);
                continue;
            }
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close = Some(j);
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    let close = close?;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let mut k = close + 2;
    let mut parens = 1usize;
    while k < chars.len() {
        match chars[k] {
            '(' => parens += 1,
            ')' => {
                parens -= 1;
                if parens == 0 {
                    break;
                }
            }
            _ => {}
        }
        k += 1;
    }
    if k >= chars.len() {
        return None;
    }
    let raw: String = chars[close + 2..k].iter().collect();
    let url = raw
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|c| c == '<' || c == '>')
        .to_string();
    Some((chars[i + 1..close].to_vec(), url, k + 1))
}

fn bare_url_len(chars: &[char], i: usize) -> Option<usize> {
    let head: String = chars[i..chars.len().min(i + 8)]
        .iter()
        .collect::<String>()
        .to_ascii_lowercase();
    let scheme = if head.starts_with("https://") {
        8
    } else if head.starts_with("http://") {
        7
    } else {
        return None;
    };
    let mut len = chars[i..]
        .iter()
        .take_while(|c| !c.is_whitespace() && !matches!(c, '<' | '>' | '"' | '`'))
        .count();
    while len > scheme {
        let last = chars[i + len - 1];
        let trailing = matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '*' | '_' | '\'');
        let unbalanced_paren = last == ')' && {
            let slice = &chars[i..i + len];
            slice.iter().filter(|&&c| c == ')').count()
                > slice.iter().filter(|&&c| c == '(').count()
        };
        if trailing || unbalanced_paren {
            len -= 1;
        } else {
            break;
        }
    }
    (len > scheme).then_some(len)
}

fn merge_spans(spans: Vec<Span>) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::with_capacity(spans.len());
    for s in spans {
        if s.text.is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if !last.code
                && !s.code
                && last.bold == s.bold
                && last.italic == s.italic
                && last.link == s.link
            {
                last.text.push_str(&s.text);
                continue;
            }
        }
        out.push(s);
    }
    out
}

// ---------------------------------------------------------------------------
// CHANGELOG
// ---------------------------------------------------------------------------

/// Una version del CHANGELOG (`## [1.0.0] - 2026-12-03`) con su texto en Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogEntry {
    pub version: String,
    pub date: String,
    pub body: String,
}

/// Lee el titulo de una version: `[1.0.0] - 2026-12-03`, `v1.0.0 (2026-12-03)` o `1.0.0`.
/// `[Sin publicar]` y cualquier titulo que no empiece por un numero devuelven `None`.
pub fn version_heading(text: &str) -> Option<(String, String)> {
    let rest = text.trim();
    let (version, tail) = if let Some(r) = rest.strip_prefix('[') {
        let close = r.find(']')?;
        (r[..close].trim(), &r[close + 1..])
    } else {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        (&rest[..end], &rest[end..])
    };
    let version = version.trim_start_matches(['v', 'V']);
    if !is_version_number(version) {
        return None;
    }
    let mut date = tail.trim().trim_start_matches(['-', '–', '—']).trim();
    if let Some(inner) = date.strip_prefix('(').and_then(|d| d.strip_suffix(')')) {
        date = inner.trim();
    }
    Some((version.to_string(), date.to_string()))
}

/// `1.0`, `1.0.0` o `1.0.0-beta.1`; no acepta titulos numerados como `1.` o `2. Pasos`.
fn is_version_number(text: &str) -> bool {
    let core = text.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() >= 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Separa el CHANGELOG en versiones, de la mas nueva a la mas vieja (orden del archivo).
pub fn parse_changelog(md: &str) -> Vec<ChangelogEntry> {
    let text = md.replace("\r\n", "\n");
    let mut out = Vec::new();
    let mut current: Option<ChangelogEntry> = None;
    let mut in_fence = false;
    for line in text.lines() {
        if fence_of(line.trim_start()).is_some() {
            in_fence = !in_fence;
        }
        if !in_fence {
            if let Some((2, content)) = heading_of(line.trim()) {
                if let Some(entry) = current.take() {
                    out.push(entry);
                }
                current = version_heading(content).map(|(version, date)| ChangelogEntry {
                    version,
                    date,
                    body: String::new(),
                });
                continue;
            }
        }
        if let Some(entry) = current.as_mut() {
            entry.body.push_str(line);
            entry.body.push('\n');
        }
    }
    if let Some(entry) = current.take() {
        out.push(entry);
    }
    for entry in &mut out {
        entry.body = entry.body.trim().to_string();
    }
    out
}

/// Versiones nuevas para quien venia de `last_seen`, hasta `current` incluida.
/// Si `last_seen` esta vacio (primera vez que se registra) solo entra la de `current`.
pub fn entries_since<'a>(
    entries: &'a [ChangelogEntry],
    last_seen: &str,
    current: &str,
) -> Vec<&'a ChangelogEntry> {
    let cur = parse_semver(current);
    let seen = last_seen.trim();
    entries
        .iter()
        .filter(|e| {
            let v = parse_semver(&e.version);
            if seen.is_empty() {
                v == cur
            } else {
                v > parse_semver(seen) && v <= cur
            }
        })
        .collect()
}

/// Novedades se abre sola una vez tras actualizar. En una instalacion nueva no: ahi va el Tour.
pub fn should_show_whats_new(onboarding_completed: bool, last_seen: &str, current: &str) -> bool {
    if !onboarding_completed {
        return false;
    }
    let seen = last_seen.trim();
    seen.is_empty() || parse_semver(current) > parse_semver(seen)
}

/// `2026-12-03` en palabras: `3 de diciembre de 2026` (si no es una fecha, la deja igual).
pub fn format_date_es(date: &str) -> String {
    const MONTHS: [&str; 12] = [
        "enero",
        "febrero",
        "marzo",
        "abril",
        "mayo",
        "junio",
        "julio",
        "agosto",
        "septiembre",
        "octubre",
        "noviembre",
        "diciembre",
    ];
    let parts: Vec<&str> = date.trim().split('-').collect();
    if let [y, m, d] = parts.as_slice() {
        if let (Ok(y), Ok(m), Ok(d)) = (y.parse::<u32>(), m.parse::<usize>(), d.parse::<u32>()) {
            if y > 1900 && (1..=12).contains(&m) && (1..=31).contains(&d) {
                return format!("{d} de {} de {y}", MONTHS[m - 1]);
            }
        }
    }
    date.trim().to_string()
}

// ---------------------------------------------------------------------------
// HTML para el instalador
// ---------------------------------------------------------------------------

/// Encabezado y pie del documento HTML.
pub struct HtmlDoc<'a> {
    pub title: &'a str,
    pub subtitle: &'a str,
    pub footer: &'a str,
}

const HTML_STYLE: &str = r#"
:root {
  --bg: #F8FAFC; --surface: #EEF2F7; --text: #0F172A; --text2: #334155; --muted: #64748B;
  --line: #D6DEE8; --accent: #0EA5E9; --link: #2563EB; --code: #E5ECF4;
}
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #0A0F1D; --surface: #0F1628; --text: #F8FAFC; --text2: #CBD5E1; --muted: #94A3B8;
    --line: #1F2A3E; --accent: #38BDF8; --link: #60A5FA; --code: #131B2C;
  }
}
* { box-sizing: border-box; border-radius: 0; }
html { background: var(--bg); }
body { margin: 0; color: var(--text2); font: 15px/1.65 "Space Grotesk", "Segoe UI", system-ui, sans-serif; }
.wrap { max-width: 860px; margin: 0 auto; padding: 28px 32px; }
header { background: var(--surface); border-bottom: 1px solid var(--line); }
.brand { font: 500 12px/1.4 "JetBrains Mono", Consolas, monospace; letter-spacing: .08em; text-transform: uppercase; color: var(--muted); }
h1 { margin: 6px 0 4px; color: var(--text); font-size: 28px; font-weight: 700; line-height: 1.25; }
.subtitle { margin: 0; color: var(--muted); }
h2 { color: var(--text); font-size: 21px; font-weight: 700; line-height: 1.3; margin: 36px 0 12px; padding-top: 18px; border-top: 1px solid var(--line); }
main > h2:first-child, nav + h2 { margin-top: 8px; }
hr + h2 { border-top: 0; padding-top: 0; margin-top: 8px; }
h2 .date { font: 400 13px "JetBrains Mono", Consolas, monospace; color: var(--muted); margin-left: 10px; white-space: nowrap; }
h3 { color: var(--text); font-size: 16.5px; font-weight: 700; margin: 24px 0 8px; }
h4, h5, h6 { color: var(--text); font-size: 15px; font-weight: 500; margin: 18px 0 6px; }
p { margin: 0 0 12px; }
ul, ol { margin: 0 0 14px; padding-left: 22px; }
li { margin: 4px 0; }
li > ul, li > ol { margin: 4px 0 0; }
li::marker { color: var(--accent); }
strong { color: var(--text); font-weight: 700; }
a { color: var(--link); text-underline-offset: 2px; }
code { font: 13px "JetBrains Mono", Consolas, monospace; background: var(--code); padding: 1px 5px; overflow-wrap: anywhere; }
pre { background: var(--code); border: 1px solid var(--line); padding: 12px 14px; white-space: pre-wrap; overflow-wrap: anywhere; }
pre code { padding: 0; background: none; }
blockquote { margin: 0 0 14px; padding: 10px 16px; background: var(--surface); border-left: 2px solid var(--accent); }
blockquote > :last-child { margin-bottom: 0; }
hr { border: 0; border-top: 1px solid var(--line); margin: 26px 0; }
table { border-collapse: collapse; margin: 0 0 14px; }
th, td { border: 1px solid var(--line); padding: 6px 10px; text-align: left; vertical-align: top; }
th { color: var(--text); background: var(--surface); font-weight: 700; }
nav.toc { display: flex; flex-wrap: wrap; gap: 6px 14px; margin: 0 0 8px; font: 13px "JetBrains Mono", Consolas, monospace; }
nav.toc .label { color: var(--muted); }
footer { border-top: 1px solid var(--line); color: var(--muted); font-size: 13px; }
"#;

/// Documento HTML autonomo (sin fuentes, scripts ni imagenes externas), claro u oscuro segun Windows.
pub fn to_html_document(doc: &HtmlDoc<'_>, blocks: &[Block]) -> String {
    let mut out = String::with_capacity(16 * 1024);
    out.push_str("<!DOCTYPE html>\n<html lang=\"es\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str("<meta name=\"color-scheme\" content=\"light dark\">\n");
    let _ = writeln!(out, "<title>{} · WinOptiAI</title>", esc(doc.title));
    out.push_str("<style>");
    out.push_str(HTML_STYLE);
    out.push_str("</style>\n</head>\n<body>\n<header><div class=\"wrap\">\n");
    out.push_str("<div class=\"brand\">WinOptiAI · by TRODAI</div>\n");
    let _ = writeln!(out, "<h1>{}</h1>", esc(doc.title));
    if !doc.subtitle.is_empty() {
        let _ = writeln!(out, "<p class=\"subtitle\">{}</p>", esc(doc.subtitle));
    }
    out.push_str("</div></header>\n<main class=\"wrap\">\n");

    let versions: Vec<String> = blocks
        .iter()
        .filter_map(|b| match b {
            Block::Heading { level: 2, spans } => version_heading(&plain_text(spans)).map(|v| v.0),
            _ => None,
        })
        .collect();
    if versions.len() >= 3 {
        out.push_str("<nav class=\"toc\"><span class=\"label\">Versiones:</span>");
        for v in &versions {
            let _ = write!(out, "<a href=\"#{}\">{}</a>", version_anchor(v), esc(v));
        }
        out.push_str("</nav>\n");
    }
    blocks_to_html(blocks, &mut out);
    out.push_str("</main>\n");
    if !doc.footer.is_empty() {
        let _ = writeln!(
            out,
            "<footer><div class=\"wrap\">{}</div></footer>",
            esc(doc.footer)
        );
    }
    out.push_str("</body>\n</html>\n");
    out
}

fn version_anchor(version: &str) -> String {
    let clean: String = version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("v{clean}")
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn blocks_to_html(blocks: &[Block], out: &mut String) {
    let mut i = 0;
    while i < blocks.len() {
        match &blocks[i] {
            Block::Heading { level, spans } => {
                let version = (*level == 2)
                    .then(|| version_heading(&plain_text(spans)))
                    .flatten();
                if let Some((v, date)) = version {
                    let _ = write!(out, "<h2 id=\"{}\">Versión {}", version_anchor(&v), esc(&v));
                    if !date.is_empty() {
                        let _ = write!(
                            out,
                            " <span class=\"date\">{}</span>",
                            esc(&format_date_es(&date))
                        );
                    }
                    out.push_str("</h2>\n");
                } else {
                    let lvl = (*level).clamp(1, 6);
                    let _ = write!(out, "<h{lvl}>");
                    spans_to_html(spans, out);
                    let _ = writeln!(out, "</h{lvl}>");
                }
            }
            Block::Paragraph(spans) => {
                out.push_str("<p>");
                spans_to_html(spans, out);
                out.push_str("</p>\n");
            }
            Block::ListItem { .. } => {
                let start = i;
                while i < blocks.len() && matches!(blocks[i], Block::ListItem { .. }) {
                    i += 1;
                }
                list_to_html(&blocks[start..i], out);
                continue;
            }
            Block::Quote(inner) => {
                out.push_str("<blockquote>\n");
                blocks_to_html(inner, out);
                out.push_str("</blockquote>\n");
            }
            Block::Code(code) => {
                out.push_str("<pre><code>");
                out.push_str(&esc(code));
                out.push_str("</code></pre>\n");
            }
            Block::Rule => out.push_str("<hr>\n"),
            Block::Table { header, rows } => {
                out.push_str("<table>\n<thead><tr>");
                for cell in header {
                    out.push_str("<th>");
                    spans_to_html(cell, out);
                    out.push_str("</th>");
                }
                out.push_str("</tr></thead>\n<tbody>\n");
                for row in rows {
                    out.push_str("<tr>");
                    for cell in row {
                        out.push_str("<td>");
                        spans_to_html(cell, out);
                        out.push_str("</td>");
                    }
                    out.push_str("</tr>\n");
                }
                out.push_str("</tbody>\n</table>\n");
            }
        }
        i += 1;
    }
}

fn list_to_html(items: &[Block], out: &mut String) {
    // Cada nivel abierto guarda su etiqueta; siempre queda un <li> abierto por nivel.
    let mut open: Vec<&'static str> = Vec::new();
    for item in items {
        let Block::ListItem {
            depth,
            marker,
            spans,
        } = item
        else {
            continue;
        };
        let tag = if matches!(marker, ListMarker::Bullet) {
            "ul"
        } else {
            "ol"
        };
        let depth = (*depth).min(open.len());
        while open.len() > depth + 1 {
            let t = open.pop().unwrap_or("ul");
            let _ = write!(out, "</li></{t}>");
        }
        if open.len() == depth + 1 {
            if open[depth] == tag {
                out.push_str("</li>");
            } else {
                let t = open.pop().unwrap_or("ul");
                let _ = write!(out, "</li></{t}>");
            }
        }
        if open.len() == depth {
            match marker {
                ListMarker::Number(n) if *n != 1 => {
                    let _ = write!(out, "<ol start=\"{n}\">");
                }
                _ => {
                    let _ = write!(out, "<{tag}>");
                }
            }
            open.push(tag);
        }
        out.push_str("<li>");
        spans_to_html(spans, out);
    }
    while let Some(t) = open.pop() {
        let _ = write!(out, "</li></{t}>");
    }
    out.push('\n');
}

fn spans_to_html(spans: &[Span], out: &mut String) {
    for s in spans {
        let link = s.link.as_deref().filter(|u| is_web_url(u));
        if let Some(url) = link {
            let _ = write!(
                out,
                "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">",
                esc(url.trim())
            );
        }
        if s.bold {
            out.push_str("<strong>");
        }
        if s.italic {
            out.push_str("<em>");
        }
        if s.code {
            out.push_str("<code>");
        }
        out.push_str(&esc(&s.text).replace('\n', "<br>"));
        if s.code {
            out.push_str("</code>");
        }
        if s.italic {
            out.push_str("</em>");
        }
        if s.bold {
            out.push_str("</strong>");
        }
        if link.is_some() {
            out.push_str("</a>");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str) -> Span {
        Span {
            text: text.to_string(),
            ..Span::default()
        }
    }

    #[test]
    fn inline_bold_italic_code_and_links() {
        let spans = parse_inline(
            "Usa **AI Boost** y *Modo Enfoque* con `run_ps` en [GitHub](https://github.com/x).",
        );
        assert_eq!(spans[0], span("Usa "));
        assert!(spans[1].bold && spans[1].text == "AI Boost");
        assert!(spans[3].italic && spans[3].text == "Modo Enfoque");
        assert!(spans[5].code && spans[5].text == "run_ps");
        assert_eq!(spans[7].text, "GitHub");
        assert_eq!(spans[7].link.as_deref(), Some("https://github.com/x"));
        assert_eq!(
            plain_text(&spans),
            "Usa AI Boost y Modo Enfoque con run_ps en GitHub."
        );
    }

    #[test]
    fn underscores_inside_words_and_unclosed_marks_stay_literal() {
        assert_eq!(
            plain_text(&parse_inline("daily_watch_hours y 5 * 3 y **sin cierre")),
            "daily_watch_hours y 5 * 3 y **sin cierre"
        );
        let spans = parse_inline("***clave*** y __fuerte__");
        assert!(spans[0].bold && spans[0].italic);
        assert!(spans[2].bold && !spans[2].italic);
    }

    #[test]
    fn bare_urls_drop_trailing_punctuation_and_only_web_links_open() {
        let spans = parse_inline("Ver https://github.com/dairo707-maker/WinOptiAI. Listo");
        assert_eq!(
            spans[1].link.as_deref(),
            Some("https://github.com/dairo707-maker/WinOptiAI")
        );
        assert!(is_web_url("https://a.b"));
        assert!(!is_web_url("ms-settings:windowsupdate"));
        assert!(!is_web_url("C:\\malo.exe"));
        assert!(!is_web_url("https://"));
        let img = parse_inline("![logo](https://x/y.png)");
        assert!(img[0].italic && img[0].link.is_none());
    }

    #[test]
    fn blocks_cover_headings_lists_quotes_code_rules_and_tables() {
        let md = "# Titulo\n\nTexto que\nsigue.\n\n- Uno\n  - Dos\n    sigue dos\n- Tres\n\n1. Primero\n2. Segundo\n\n> **Aviso:**\n> 1. Paso\n\n```powershell\nGet-FileHash x\n```\n\n---\n\n| A | B |\n|---|:-:|\n| `x|y` | 2 |\n<!-- oculto -->\n";
        let blocks = parse(md);
        assert!(matches!(&blocks[0], Block::Heading { level: 1, .. }));
        assert_eq!(blocks[1], Block::Paragraph(vec![span("Texto que sigue.")]));
        match &blocks[3] {
            Block::ListItem { depth, spans, .. } => {
                assert_eq!(*depth, 1);
                assert_eq!(plain_text(spans), "Dos sigue dos");
            }
            other => panic!("se esperaba lista: {other:?}"),
        }
        assert!(matches!(&blocks[4], Block::ListItem { depth: 0, .. }));
        assert!(matches!(
            &blocks[6],
            Block::ListItem {
                marker: ListMarker::Number(2),
                ..
            }
        ));
        match &blocks[7] {
            Block::Quote(inner) => {
                assert!(matches!(
                    &inner[1],
                    Block::ListItem {
                        marker: ListMarker::Number(1),
                        ..
                    }
                ));
            }
            other => panic!("se esperaba cita: {other:?}"),
        }
        assert_eq!(blocks[8], Block::Code("Get-FileHash x".to_string()));
        assert_eq!(blocks[9], Block::Rule);
        match &blocks[10] {
            Block::Table { header, rows } => {
                assert_eq!(header.len(), 2);
                assert_eq!(plain_text(&rows[0][0]), "x|y");
            }
            other => panic!("se esperaba tabla: {other:?}"),
        }
        assert_eq!(blocks.len(), 11);
    }

    #[test]
    fn changelog_versions_since_last_seen() {
        let md = "# Registro\n\nIntro.\n\n## [1.0.0] - 2026-12-03\n\n### Agregado\n- Rust\n\n## [0.6.10] - 2026-11-30\n\n- Antivirus\n\n## [0.6.9] - 2026-11-28\n\n```\n## [9.9.9] no es version\n```\n";
        let entries = parse_changelog(md);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].version, "1.0.0");
        assert_eq!(entries[0].date, "2026-12-03");
        assert!(entries[0].body.starts_with("### Agregado"));
        assert!(entries[2].body.contains("## [9.9.9]"));

        let since: Vec<&str> = entries_since(&entries, "0.6.9", "1.0.0")
            .iter()
            .map(|e| e.version.as_str())
            .collect();
        assert_eq!(since, vec!["1.0.0", "0.6.10"]);
        assert_eq!(entries_since(&entries, "", "1.0.0").len(), 1);
        assert!(entries_since(&entries, "1.0.0", "1.0.0").is_empty());

        assert!(should_show_whats_new(true, "", "1.0.0"));
        assert!(should_show_whats_new(true, "0.6.10", "1.0.0"));
        assert!(!should_show_whats_new(true, "1.0.0", "1.0.0"));
        assert!(!should_show_whats_new(false, "", "1.0.0"));
        assert_eq!(version_heading("[Sin publicar]"), None);
        assert_eq!(version_heading("1. Qué descargar"), None);
        assert_eq!(
            version_heading("2. Comprobar el archivo (recomendado)"),
            None
        );
        assert_eq!(
            version_heading("v1.0.0 (2026-12-03)"),
            Some(("1.0.0".to_string(), "2026-12-03".to_string()))
        );
        assert_eq!(
            version_heading("[1.1.0-beta.2] - 2027-01-10"),
            Some(("1.1.0-beta.2".to_string(), "2027-01-10".to_string()))
        );
        assert_eq!(format_date_es("2026-12-03"), "3 de diciembre de 2026");
        assert_eq!(format_date_es("pronto"), "pronto");
    }

    #[test]
    fn html_is_escaped_self_contained_and_nests_lists() {
        let md = "## [1.0.0] - 2026-12-03\n\n- A <b>\n  - B\n- [C](https://x.y) y [mal](javascript:alert(1))\n";
        let html = to_html_document(
            &HtmlDoc {
                title: "Novedades",
                subtitle: "Versión 1.0.0",
                footer: "Pie",
            },
            &parse(md),
        );
        assert!(html.contains("<h2 id=\"v1-0-0\">Versión 1.0.0 <span class=\"date\">3 de diciembre de 2026</span></h2>"));
        assert!(
            html.contains("<ul><li>A &lt;b&gt;<ul><li>B</li></ul></li><li><a href=\"https://x.y\"")
        );
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("src=") && !html.contains("<script") && !html.contains("@import"));
    }
}
