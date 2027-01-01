//! Korean localization of mods and plugins (PUBLISHER_PLAN §5.1).
//!
//! The Publisher downloads the chosen files (verified by Modrinth's sha512), finds translatable
//! text inside (`assets/<ns>/lang/en_us.json` of mods; `.yml`/`.properties` message files of
//! plugins), and keeps the admin's translations in `<project>/translations/`. On publish each
//! translation becomes one of:
//!
//! - **pack** — client mods: every translation goes into one generated Fabric mod
//!   (`mods/dot-lang-ko_kr.jar`, assets only). Original jars stay untouched and still come from
//!   Modrinth, so no modified file of someone else is redistributed.
//! - **patch** — the translated file is written into a copy of the original jar, which is then
//!   published as the admin's own object. Allowed only when the license permits modified
//!   redistribution, or when the admin confirms they have permission.
//! - **data** — a separate file (e.g. `plugins/LuckPerms/messages.yml`) next to the plugin.

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha512};

use crate::check::{check_path, client_reserved, server_reserved};
use crate::error::{Error, Result, invalid, io};
use crate::project::{CLIENT, ItemSource, Placement, Project, RemoteFile};

pub const LANG: &str = "ko_kr";
/// Modrinth project of Fabric API
const FABRIC_API: &str = "P7dR8mSH";
pub const TRANSLATIONS_DIR: &str = "translations";
pub const CACHE_DIR: &str = ".cache";
/// Client path of the generated language pack
pub const PACK_PATH: &str = "mods/dot-lang-ko_kr.jar";
const MAX_TEXT: u64 = 4 * 1024 * 1024;
const MAX_JAR: u64 = 512 * 1024 * 1024;

// ---------------------------------------------------------------- download cache

/// The jar a placement puts in: the Modrinth file (cached, checked) or a jar the admin put in
/// themselves ("내 파일 넣기", `files/jars/…`)
pub fn item_jar(project_dir: &Path, item: &crate::project::Item, placement: &Placement) -> Result<Vec<u8>> {
    if let Some(file) = &placement.file {
        return original(project_dir, file);
    }
    match &item.source {
        ItemSource::Local { path, .. } if path.to_ascii_lowercase().ends_with(".jar") => {
            check_path(path).map_err(invalid)?;
            let src = project_dir.join(crate::store::FILES_DIR).join(path);
            let meta = std::fs::metadata(&src).map_err(|_| Error::NotFound(format!("files/{path}")))?;
            if meta.len() > MAX_JAR {
                return Err(invalid(format!("{path} is too large")));
            }
            std::fs::read(&src).map_err(io("read", &src))
        }
        _ => Err(invalid("no file chosen")),
    }
}

fn cached(project_dir: &Path, f: &RemoteFile) -> Result<(PathBuf, Option<Vec<u8>>)> {
    if f.sha512.len() != 128 || !f.sha512.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid(format!("{}: bad sha512", f.filename)));
    }
    let path = project_dir
        .join(CACHE_DIR)
        .join("files")
        .join(&f.sha512[..2])
        .join(&f.sha512);
    if let Ok(bytes) = std::fs::read(&path)
        && bytes.len() as u64 == f.size
        && hex::encode(Sha512::digest(&bytes)) == f.sha512
    {
        return Ok((path, Some(bytes)));
    }
    Ok((path, None))
}

/// The original file without keeping it (a copy kept earlier is used)
pub(crate) fn fetch(project_dir: &Path, f: &RemoteFile) -> Result<Vec<u8>> {
    match cached(project_dir, f)? {
        (_, Some(bytes)) => Ok(bytes),
        _ => download(f),
    }
}

/// The original file, from `<project>/.cache/files/` or downloaded and checked (size, sha512)
pub fn original(project_dir: &Path, f: &RemoteFile) -> Result<Vec<u8>> {
    let (path, bytes) = cached(project_dir, f)?;
    if let Some(bytes) = bytes {
        return Ok(bytes);
    }
    let bytes = download(f)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
    }
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, &bytes).map_err(io("write", &tmp))?;
    std::fs::rename(&tmp, &path).map_err(io("write", &path))?;
    Ok(bytes)
}

fn download(f: &RemoteFile) -> Result<Vec<u8>> {
    if !f.url.starts_with("https://") || f.size > MAX_JAR {
        return Err(invalid(format!("{}: cannot download {}", f.filename, f.url)));
    }
    let mut response = agent()
        .get(&f.url)
        .call()
        .map_err(|e| Error::Network(format!("{}: {e}", f.filename)))?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(f.size + 1)
        .read_to_vec()
        .map_err(|e| Error::Network(format!("{}: {e}", f.filename)))?;
    if bytes.len() as u64 != f.size || hex::encode(Sha512::digest(&bytes)) != f.sha512 {
        return Err(Error::Network(format!(
            "{}: the download does not match Modrinth's hash",
            f.filename
        )));
    }
    Ok(bytes)
}

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_global(Some(Duration::from_secs(300)))
        .user_agent(concat!(
            "Doteuu-Graphics/Dot-Publisher/",
            env!("CARGO_PKG_VERSION"),
            " (+https://doteuu.com)"
        ))
        .build()
        .into()
}

// ---------------------------------------------------------------- formats

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// Minecraft language JSON: one flat object of strings
    Json,
    /// Java properties (`key=value`, `\uXXXX`)
    Properties,
    /// YAML message files; string scalars are translated, structure and comments kept
    Yaml,
}

impl Format {
    pub fn of(entry: &str) -> Option<Self> {
        let lower = entry.to_ascii_lowercase();
        if lower.ends_with(".json") {
            Some(Self::Json)
        } else if lower.ends_with(".properties") {
            Some(Self::Properties)
        } else if lower.ends_with(".yml") || lower.ends_with(".yaml") {
            Some(Self::Yaml)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Row {
    pub key: String,
    pub source: String,
}

/// Translatable strings of a file, in file order
pub fn parse(format: Format, text: &str) -> Result<Vec<Row>> {
    match format {
        Format::Json => {
            let map: Map<String, Value> =
                serde_json::from_str(text).map_err(|e| invalid(format!("not a language file ({e})")))?;
            Ok(map
                .into_iter()
                .filter_map(|(key, v)| {
                    v.as_str().map(|s| Row {
                        key,
                        source: s.to_owned(),
                    })
                })
                .collect())
        }
        Format::Properties => Ok(properties(text)
            .into_iter()
            .map(|p| Row {
                key: p.key,
                source: p.value,
            })
            .collect()),
        Format::Yaml => Ok(yaml(text)
            .into_iter()
            .map(|y| Row {
                key: y.key,
                source: y.value,
            })
            .collect()),
    }
}

/// The file with `strings` (key → Korean) put in. JSON keeps only translated keys (a language
/// file falls back to English by itself); the other formats keep the whole file.
pub fn render(format: Format, source: &str, strings: &Map<String, Value>) -> Result<String> {
    let get = |k: &str| strings.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
    match format {
        Format::Json => {
            let rows = parse(Format::Json, source)?;
            let mut out = Map::new();
            for r in rows {
                if let Some(v) = get(&r.key) {
                    out.insert(r.key, Value::String(v.to_owned()));
                }
            }
            let mut s = serde_json::to_string_pretty(&Value::Object(out)).expect("json");
            s.push('\n');
            Ok(s)
        }
        Format::Properties => {
            let lines: Vec<&str> = source.split('\n').collect();
            let mut out = Vec::with_capacity(lines.len());
            let mut i = 0;
            let entries = properties(source);
            let mut by_line: HashMap<usize, &Prop> = entries.iter().map(|p| (p.first_line, p)).collect();
            while i < lines.len() {
                if let Some(p) = by_line.remove(&i)
                    && let Some(v) = get(&p.key)
                {
                    out.push(format!("{}={}", p.raw_key, escape_properties(v)));
                    i = p.last_line + 1;
                    continue;
                }
                out.push(lines[i].trim_end_matches('\r').to_owned());
                i += 1;
            }
            Ok(out.join("\n"))
        }
        Format::Yaml => {
            let mut lines: Vec<String> = source
                .split('\n')
                .map(|l| l.trim_end_matches('\r').to_owned())
                .collect();
            for y in yaml(source) {
                if let Some(v) = get(&y.key) {
                    let line = &mut lines[y.line];
                    line.replace_range(y.start..y.end, &quote_yaml(v));
                }
            }
            Ok(lines.join("\n"))
        }
    }
}

struct Prop {
    key: String,
    raw_key: String,
    value: String,
    first_line: usize,
    last_line: usize,
}

fn properties(text: &str) -> Vec<Prop> {
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let first = i;
        let trimmed = lines[i].trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            i += 1;
            continue;
        }
        // join continuation lines (odd number of trailing backslashes)
        let mut logical = String::from(trimmed);
        while ends_with_odd_backslashes(&logical) && i + 1 < lines.len() {
            logical.pop();
            i += 1;
            logical.push_str(lines[i].trim_start());
        }
        let last = i;
        i += 1;
        // key ends at the first unescaped '=', ':' or whitespace
        let chars: Vec<char> = logical.chars().collect();
        let mut k = 0;
        while k < chars.len() {
            match chars[k] {
                '\\' => k += 2,
                '=' | ':' | ' ' | '\t' => break,
                _ => k += 1,
            }
        }
        let k = k.min(chars.len());
        let raw_key: String = chars[..k].iter().collect();
        let mut v = k;
        while v < chars.len() && (chars[v] == ' ' || chars[v] == '\t') {
            v += 1;
        }
        if v < chars.len() && (chars[v] == '=' || chars[v] == ':') {
            v += 1;
        }
        while v < chars.len() && (chars[v] == ' ' || chars[v] == '\t') {
            v += 1;
        }
        let raw_value: String = chars[v..].iter().collect();
        out.push(Prop {
            key: unescape_properties(&raw_key),
            raw_key,
            value: unescape_properties(&raw_value),
            first_line: first,
            last_line: last,
        });
    }
    out
}

fn ends_with_odd_backslashes(s: &str) -> bool {
    s.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1
}

fn unescape_properties(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('f') => out.push('\u{c}'),
            Some('u') => {
                let hex: String = it.by_ref().take(4).collect();
                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// ASCII only, so the file reads the same as ISO-8859-1 or UTF-8
fn escape_properties(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            ' ' if i == 0 => out.push_str("\\ "),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// A string scalar in a YAML file: where its text sits (byte range in that line)
struct YamlString {
    key: String,
    value: String,
    line: usize,
    start: usize,
    end: usize,
}

/// Line-based reader for message files: block mappings, block lists (`- …`, `- key: …`),
/// quoted and plain string scalars. Block scalars (`|`, `>`) and flow collections are left as
/// they are. Numbers, booleans and null are not text.
fn yaml(text: &str) -> Vec<YamlString> {
    let mut out = Vec::new();
    // (indent, path) of open mappings / list items
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut counters: HashMap<(String, usize), usize> = HashMap::new();
    let mut block: Option<usize> = None;
    for (n, raw) in text.split('\n').enumerate() {
        let line = raw.trim_end_matches('\r');
        let content = line.trim_start_matches(' ');
        let indent = line.len() - content.len();
        if content.is_empty()
            || content.starts_with('#')
            || content == "---"
            || content == "..."
            || content.starts_with('\t')
        {
            continue;
        }
        if let Some(b) = block {
            if indent > b {
                continue;
            }
            block = None;
        }
        while stack.last().is_some_and(|(i, _)| *i >= indent) {
            stack.pop();
        }
        let parent = stack.last().map(|(_, p)| p.clone()).unwrap_or_default();
        let mut at = indent;
        let mut body = content;
        let mut owner = parent.clone();
        if body == "-" || body.starts_with("- ") {
            let idx = counters.entry((parent.clone(), indent)).or_insert(0);
            owner = format!("{parent}[{idx}]");
            *idx += 1;
            stack.push((indent, owner.clone()));
            let rest = body.get(2..).unwrap_or("");
            let skip = rest.len() - rest.trim_start_matches(' ').len();
            at = indent + 2 + skip;
            body = rest.trim_start_matches(' ');
            if body.is_empty() {
                continue;
            }
            if mapping_key(body).is_none() {
                if let Some((value, s, e)) = scalar(body) {
                    out.push(YamlString {
                        key: owner,
                        value,
                        line: n,
                        start: at + s,
                        end: at + e,
                    });
                }
                continue;
            }
        }
        let Some((key, after_off)) = mapping_key(body) else {
            continue;
        };
        let path = if owner.is_empty() {
            key
        } else {
            format!("{owner}.{key}")
        };
        let after = &body[after_off..];
        let trimmed = after.trim_start_matches(' ');
        let value_off = at + after_off + (after.len() - trimmed.len());
        if trimmed.is_empty() || trimmed.starts_with('#') {
            stack.push((at, path));
        } else if trimmed.starts_with('|') || trimmed.starts_with('>') {
            block = Some(at);
        } else if trimmed.starts_with('[')
            || trimmed.starts_with('{')
            || trimmed.starts_with('&')
            || trimmed.starts_with('*')
            || trimmed.starts_with('!')
        {
            // flow collections, anchors, tags: left as they are
        } else if let Some((value, s, e)) = scalar(trimmed) {
            out.push(YamlString {
                key: path,
                value,
                line: n,
                start: value_off + s,
                end: value_off + e,
            });
        }
    }
    out
}

/// `key: …` → (key, byte offset just after the colon)
fn mapping_key(body: &str) -> Option<(String, usize)> {
    if body.starts_with('"') || body.starts_with('\'') {
        let q = body.as_bytes()[0] as char;
        let close = body[1..].find(q)? + 1;
        let rest = &body[close + 1..];
        let colon = rest.strip_prefix(':')?;
        if !(colon.is_empty() || colon.starts_with(' ')) {
            return None;
        }
        return Some((body[1..close].to_owned(), close + 2));
    }
    let mut search = 0;
    while let Some(i) = body[search..].find(':') {
        let i = search + i;
        let next = body[i + 1..].chars().next();
        if next.is_none() || next == Some(' ') {
            let key = body[..i].trim_end();
            if key.is_empty() || key.contains(" #") {
                return None;
            }
            return Some((key.to_owned(), i + 1));
        }
        search = i + 1;
    }
    None
}

/// A string scalar at the start of `s` → (value, start, end) as byte offsets in `s`
fn scalar(s: &str) -> Option<(String, usize, usize)> {
    match s.as_bytes().first()? {
        b'"' => {
            let mut value = String::new();
            let mut it = s.char_indices().skip(1);
            while let Some((i, c)) = it.next() {
                match c {
                    '"' => return Some((value, 0, i + 1)),
                    '\\' => match it.next()?.1 {
                        'n' => value.push('\n'),
                        't' => value.push('\t'),
                        '"' => value.push('"'),
                        '\\' => value.push('\\'),
                        '/' => value.push('/'),
                        'u' => {
                            let hex: String = (0..4).filter_map(|_| it.next().map(|(_, c)| c)).collect();
                            value.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)?);
                        }
                        other => {
                            value.push('\\');
                            value.push(other);
                        }
                    },
                    c => value.push(c),
                }
            }
            None
        }
        b'\'' => {
            let mut value = String::new();
            let bytes = s.as_bytes();
            let mut i = 1;
            while i < bytes.len() {
                if bytes[i] == b'\'' {
                    if bytes.get(i + 1) == Some(&b'\'') {
                        value.push('\'');
                        i += 2;
                        continue;
                    }
                    return Some((value, 0, i + 1));
                }
                let ch = s[i..].chars().next()?;
                value.push(ch);
                i += ch.len_utf8();
            }
            None
        }
        _ => {
            let end = s.find(" #").unwrap_or(s.len());
            let v = s[..end].trim_end();
            let lower = v.to_ascii_lowercase();
            let not_text = v.is_empty()
                || ["true", "false", "yes", "no", "on", "off", "null", "~"].contains(&lower.as_str())
                || v.parse::<f64>().is_ok();
            if not_text {
                None
            } else {
                Some((v.to_owned(), 0, v.len()))
            }
        }
    }
}

fn quote_yaml(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------- jars

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    /// Path inside the jar
    pub entry: String,
    pub format: Format,
    pub keys: usize,
    /// Korean file already in the jar, if any
    pub korean: Option<String>,
    /// Looks like a language/messages file
    pub recommended: bool,
    /// Suggested output: jar entry for `patch`, file path for `data`
    pub patch_entry: String,
    pub data_path: String,
    /// File name to ask a translator (an AI) to hand the translation back as
    pub ai_file: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JarInfo {
    /// `name` from plugin.yml / paper-plugin.yml / velocity-plugin.json
    pub plugin_name: Option<String>,
    pub candidates: Vec<Candidate>,
}

fn read_jar(bytes: &[u8]) -> Result<zip::ZipArchive<std::io::Cursor<&[u8]>>> {
    zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| invalid(format!("not a jar ({e})")))
}

/// A text entry of the jar (UTF-8, BOM removed)
pub fn read_entry(jar: &[u8], entry: &str) -> Result<String> {
    let mut zip = read_jar(jar)?;
    let mut f = zip.by_name(entry).map_err(|_| Error::NotFound(entry.to_owned()))?;
    if f.size() > MAX_TEXT {
        return Err(invalid(format!("{entry} is too large")));
    }
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).map_err(|e| invalid(e.to_string()))?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok(text.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(text))
}

const LANG_WORDS: &[&str] = &[
    "lang",
    "locale",
    "message",
    "translation",
    "language",
    "i18n",
    "msg",
    "text",
];
const EN_TOKENS: &[&str] = &["en_us", "en-us", "en_gb", "english", "en"];
const KO_TOKENS: &[&str] = &["ko_kr", "ko-kr", "korean", "ko", "kr"];
/// Other languages: their files are not sources to translate from
const OTHER_LANGS: &[&str] = &[
    "ar",
    "bg",
    "ca",
    "cs",
    "cz",
    "da",
    "de",
    "el",
    "es",
    "et",
    "fa",
    "fi",
    "fil",
    "fr",
    "he",
    "hi",
    "hr",
    "hu",
    "id",
    "it",
    "ja",
    "jp",
    "lt",
    "lv",
    "ms",
    "nl",
    "no",
    "nb",
    "pl",
    "pt",
    "br",
    "ro",
    "ru",
    "sk",
    "sl",
    "sr",
    "sv",
    "th",
    "tr",
    "tw",
    "uk",
    "ua",
    "vi",
    "zh",
    "cn",
    "chinese",
    "japanese",
    "german",
    "french",
    "spanish",
    "russian",
    "polish",
    "italian",
    "portuguese",
    "turkish",
    "dutch",
];

/// Splits a file stem into word tokens (`messages_en` → `messages`, `en`)
fn tokens(stem: &str) -> Vec<String> {
    let lower = stem.to_ascii_lowercase();
    let mut out: Vec<String> = lower.split(['_', '-', '.']).map(str::to_owned).collect();
    out.push(lower.clone());
    out
}

/// The name of the translated file to ask for: the Korean name when the file's name says its
/// language (`en_us.json` → `ko_kr.json`, `messages_en.yml` → `messages_ko.yml`), else the
/// original name with `_KR` before the extension (`config.yml` → `config_KR.yml`)
pub fn korean_file_name(entry: &str) -> String {
    let file = entry.rsplit('/').next().unwrap_or(entry);
    if let Some(ko) = ko_variant(file) {
        return ko;
    }
    match file.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem}_KR.{ext}"),
        _ => format!("{file}_KR"),
    }
}

fn ko_variant(entry: &str) -> Option<String> {
    let (dir, file) = entry
        .rsplit_once('/')
        .map(|(d, f)| (format!("{d}/"), f))
        .unwrap_or((String::new(), entry));
    let (stem, ext) = file.rsplit_once('.')?;
    let lower = stem.to_ascii_lowercase();
    for en in EN_TOKENS {
        for (pos, _) in lower.match_indices(en) {
            let before = lower[..pos].chars().last();
            let after = lower[pos + en.len()..].chars().next();
            let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_ascii_alphanumeric());
            if boundary(before) && boundary(after) {
                let original = &stem[pos..pos + en.len()];
                let ko = match *en {
                    "en_us" | "en_gb" => {
                        if original.contains("US") || original.contains("GB") {
                            "ko_KR"
                        } else {
                            "ko_kr"
                        }
                    }
                    "en-us" => {
                        if original.contains("US") {
                            "ko-KR"
                        } else {
                            "ko-kr"
                        }
                    }
                    "english" => "korean",
                    _ => "ko",
                };
                return Some(format!("{dir}{}{ko}{}.{ext}", &stem[..pos], &stem[pos + en.len()..]));
            }
        }
    }
    None
}

pub fn scan(jar: &[u8]) -> Result<JarInfo> {
    let mut zip = read_jar(jar)?;
    let names: Vec<String> = (0..zip.len())
        .filter_map(|i| {
            zip.by_index_raw(i)
                .ok()
                .and_then(|f| f.name().ok().map(|n| n.into_owned()))
        })
        .collect();
    let lower: HashMap<String, String> = names.iter().map(|n| (n.to_ascii_lowercase(), n.clone())).collect();
    drop(zip);
    let plugin_name = plugin_name(jar, &names);
    let mut candidates = Vec::new();
    for name in &names {
        let l = name.to_ascii_lowercase();
        if name.ends_with('/')
            || l.starts_with("meta-inf/")
            || l.ends_with("plugin.yml")
            || l.ends_with("velocity-plugin.json")
        {
            continue;
        }
        let Some(format) = Format::of(name) else { continue };
        let file = name.rsplit('/').next().unwrap_or(name);
        let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
        let toks = tokens(stem);
        let is_ko = toks.iter().any(|t| KO_TOKENS.contains(&t.as_str()));
        let other_lang = toks.iter().any(|t| OTHER_LANGS.contains(&t.as_str()))
            || (l.contains("/lang/") && l.ends_with(".json") && !l.ends_with("/en_us.json"));
        if is_ko || other_lang {
            continue;
        }
        let mc_lang = l.starts_with("assets/") && l.contains("/lang/") && l.ends_with("/en_us.json");
        if format == Format::Json && !mc_lang {
            continue;
        }
        if l.starts_with("assets/") && !mc_lang || l.starts_with("data/") {
            continue;
        }
        let in_lang_dir = LANG_WORDS.iter().any(|w| l.contains(w));
        let en_named = toks.iter().any(|t| EN_TOKENS.contains(&t.as_str()));
        let top_level = !name.contains('/');
        if !(mc_lang || in_lang_dir || en_named || top_level) {
            continue;
        }
        let Ok(text) = read_entry(jar, name) else { continue };
        let Ok(rows) = parse(format, &text) else { continue };
        if rows.is_empty() {
            continue;
        }
        let korean_entry = if mc_lang {
            Some(name.replace("en_us.json", "ko_kr.json"))
        } else {
            ko_variant(name)
        };
        let korean = korean_entry
            .as_ref()
            .and_then(|k| lower.get(&k.to_ascii_lowercase()).cloned());
        let patch_entry = korean.clone().or(korean_entry).unwrap_or_else(|| name.clone());
        let base = plugin_name
            .as_deref()
            .map(|p| format!("plugins/{p}/"))
            .unwrap_or_else(|| "config/".into());
        let data_name = patch_entry.rsplit('/').next().unwrap_or(file).to_owned();
        candidates.push(Candidate {
            entry: name.clone(),
            format,
            keys: rows.len(),
            korean,
            recommended: mc_lang || in_lang_dir || en_named,
            patch_entry,
            data_path: format!("{base}{data_name}"),
            ai_file: korean_file_name(name),
        });
    }
    candidates.sort_by(|a, b| b.recommended.cmp(&a.recommended).then(a.entry.cmp(&b.entry)));
    Ok(JarInfo {
        plugin_name,
        candidates,
    })
}

fn plugin_name(jar: &[u8], names: &[String]) -> Option<String> {
    for meta in ["plugin.yml", "paper-plugin.yml"] {
        if names.iter().any(|n| n == meta)
            && let Ok(text) = read_entry(jar, meta)
        {
            for line in text.lines() {
                if let Some(v) = line.strip_prefix("name:") {
                    let v = v.trim().trim_matches(['"', '\'']);
                    if !v.is_empty() && check_path(v).is_ok() && !v.contains('/') {
                        return Some(v.to_owned());
                    }
                }
            }
        }
    }
    if names.iter().any(|n| n == "velocity-plugin.json")
        && let Ok(text) = read_entry(jar, "velocity-plugin.json")
        && let Ok(v) = serde_json::from_str::<Value>(&text)
    {
        let name = v["id"].as_str().or(v["name"].as_str())?;
        if check_path(name).is_ok() && !name.contains('/') {
            return Some(name.to_owned());
        }
    }
    None
}

/// Copy of `jar` with `replace` entries added or replaced (other entries copied unchanged)
pub fn patch_jar(jar: &[u8], replace: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    let mut src = read_jar(jar)?;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut out = zip::ZipWriter::new(&mut buf);
        for i in 0..src.len() {
            let f = src.by_index_raw(i).map_err(|e| invalid(e.to_string()))?;
            let name = f.name().map_err(|e| invalid(e.to_string()))?.into_owned();
            if replace.iter().any(|(n, _)| *n == name) {
                continue;
            }
            out.raw_copy_file(f).map_err(|e| invalid(e.to_string()))?;
        }
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        let mut sorted: Vec<&(String, Vec<u8>)> = replace.iter().collect();
        sorted.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, bytes) in sorted {
            out.start_file(name.as_str(), options)
                .map_err(|e| invalid(e.to_string()))?;
            out.write_all(bytes).map_err(|e| invalid(e.to_string()))?;
        }
        out.finish().map_err(|e| invalid(e.to_string()))?;
    }
    Ok(buf.into_inner())
}

/// The game keeps all texts in one map and goes through the namespaces in the order of a Java
/// `HashMap`. The hash of this name ends in 16 one bits, so its bucket is the last one.
const LAST_NAMESPACE: &str = "dot_lang_claz";

/// Assets-only Fabric mod carrying every client translation (`assets/<ns>/lang/ko_kr.json`).
///
/// Mods' language files are read in the order of the mods' ids and the last one wins, but one file
/// that does not parse ends its whole namespace. So the texts go in twice: first in line (they stay
/// when a mod's own Korean file is broken) and, as a mod inside this one, last in line (they win over
/// the Korean a mod brings itself). The last one also has all of them in [`LAST_NAMESPACE`], for the
/// namespaces a broken file ends before its turn comes.
pub fn language_pack(project: &Project, files: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    const LAST: &str = "META-INF/jars/last.jar";
    let name = format!("{} 한국어 팩", project.name);
    let pack = |mut modjson: Value, more: Option<(String, Vec<u8>)>| {
        let rest = serde_json::json!({
            "schemaVersion": 1,
            "version": "1.0.0",
            "name": name,
            "description": "Korean translations made with Dot Publisher",
            "environment": "client",
            "depends": { "fabricloader": "*" }
        });
        let all = modjson.as_object_mut().expect("object");
        all.extend(rest.as_object().cloned().expect("object"));
        let mut list = vec![("fabric.mod.json".to_owned(), serde_json::to_vec_pretty(&modjson).expect("json"))];
        list.extend(more);
        list.extend(files.iter().cloned());
        patch_jar(&empty_zip()?, &list)
    };
    let mut all = Map::new();
    for (_, bytes) in files {
        if let Ok(Value::Object(texts)) = serde_json::from_slice(bytes) {
            all.extend(texts);
        }
    }
    let last = pack(
        serde_json::json!({ "id": "zz-dot-lang-ko-kr", "custom": { "modmenu": { "parent": "a-dot-lang-ko-kr", "badges": ["library"] } } }),
        Some((
            format!("assets/{LAST_NAMESPACE}/lang/{LANG}.json"),
            serde_json::to_vec_pretty(&all).expect("json"),
        )),
    )?;
    pack(
        serde_json::json!({ "id": "a-dot-lang-ko-kr", "jars": [{ "file": LAST }] }),
        Some((LAST.to_owned(), last)),
    )
}

fn empty_zip() -> Result<Vec<u8>> {
    let mut buf = std::io::Cursor::new(Vec::new());
    zip::ZipWriter::new(&mut buf)
        .finish()
        .map_err(|e| invalid(e.to_string()))?;
    Ok(buf.into_inner())
}

// ---------------------------------------------------------------- licenses

/// Licenses that allow modified copies to be redistributed (SPDX ids, `-only`/`-or-later` ignored)
const OPEN: &[&str] = &[
    "MIT",
    "MIT-0",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "MPL-2.0",
    "LGPL-2.1",
    "LGPL-3.0",
    "GPL-2.0",
    "GPL-3.0",
    "AGPL-3.0",
    "CC0-1.0",
    "Unlicense",
    "EUPL-1.2",
    "CC-BY-4.0",
    "CC-BY-SA-4.0",
    "OSL-3.0",
    "WTFPL",
];

pub fn license_allows_patch(id: Option<&str>) -> bool {
    let Some(id) = id else { return false };
    let base = id
        .trim_end_matches("-only")
        .trim_end_matches("-or-later")
        .trim_end_matches('+');
    OPEN.iter().any(|o| o.eq_ignore_ascii_case(base))
}

// ---------------------------------------------------------------- saved translations

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Pack,
    Patch,
    Data,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Unit {
    /// Source file inside the jar
    pub entry: String,
    pub format: Format,
    pub mode: Mode,
    /// `patch`: entry written into the jar. `data`: path in the game/server folder. `pack`: unused
    #[serde(default)]
    pub out: String,
    /// The admin confirmed they may redistribute a modified file (license does not allow it)
    #[serde(default)]
    pub permission: bool,
    /// key → Korean; empty values are not kept
    pub strings: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct UnitFile {
    units: Vec<Unit>,
}

fn unit_path(project_dir: &Path, item_id: &str, target: &str) -> Result<PathBuf> {
    let safe: String = item_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    crate::project::check_id(target, "target")?;
    Ok(project_dir
        .join(TRANSLATIONS_DIR)
        .join(safe)
        .join(format!("{target}.json")))
}

/// Translation files of every item kept for one server (`translations/<item>/<target>.json`)
fn target_files(project_dir: &Path, target: &str) -> Vec<PathBuf> {
    let name = format!("{target}.json");
    std::fs::read_dir(project_dir.join(TRANSLATIONS_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join(&name))
        .filter(|p| p.is_file())
        .collect()
}

/// A new server starts with the translations of the one it copies
pub fn copy_target(project_dir: &Path, from: &str, to: &str) -> Result<()> {
    crate::project::check_id(to, "target")?;
    for path in target_files(project_dir, from) {
        let dest = path.with_file_name(format!("{to}.json"));
        std::fs::copy(&path, &dest).map_err(io("copy", &path))?;
    }
    Ok(())
}

/// Translations of an item that got another id (an own jar replaced by one with another name).
/// What an older item of that name left is put in the trash.
pub fn move_item(store: &crate::store::Store, project_id: &str, from: &str, to: &str) -> Result<()> {
    let project_dir = store.project_dir(project_id)?;
    let dir = |id: &str| Ok(unit_path(&project_dir, id, "x")?.parent().expect("has a parent").to_owned());
    let (from, to): (PathBuf, PathBuf) = (dir(from)?, dir(to)?);
    if from == to || !from.is_dir() {
        return Ok(());
    }
    if to.exists() {
        store.to_trash(&to, "translations", project_id)?;
    }
    std::fs::rename(&from, &to).map_err(io("move", &from))
}

/// Translations of a server taken out of the project
pub fn drop_target(project_dir: &Path, target: &str) -> Result<()> {
    for path in target_files(project_dir, target) {
        std::fs::remove_file(&path).map_err(io("remove", &path))?;
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir(dir); // only when nothing else is left
        }
    }
    Ok(())
}

pub fn units(project_dir: &Path, item_id: &str, target: &str) -> Result<Vec<Unit>> {
    let path = unit_path(project_dir, item_id, target)?;
    match std::fs::read(&path) {
        Ok(bytes) => Ok(serde_json::from_slice::<UnitFile>(&bytes)
            .map_err(|e| invalid(format!("{}: {e}", path.display())))?
            .units),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(io("read", &path)(e)),
    }
}

fn write_units(project_dir: &Path, item_id: &str, target: &str, units: Vec<Unit>) -> Result<()> {
    let path = unit_path(project_dir, item_id, target)?;
    if units.is_empty() {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
    }
    let mut bytes = serde_json::to_vec_pretty(&UnitFile { units }).expect("json");
    bytes.push(b'\n');
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).map_err(io("write", &tmp))?;
    std::fs::rename(&tmp, &path).map_err(io("write", &path))
}

/// Checks and stores one unit (replacing the one for the same entry)
pub fn save(project: &Project, project_dir: &Path, item_id: &str, target: &str, mut unit: Unit) -> Result<Unit> {
    let (item, placement) = find(project, item_id, target)?;
    let jar = item_jar(project_dir, item, placement)?;
    let text = read_entry(&jar, &unit.entry)?;
    let keys: std::collections::HashSet<String> = parse(unit.format, &text)?.into_iter().map(|r| r.key).collect();
    unit.strings
        .retain(|k, v| keys.contains(k) && v.as_str().is_some_and(|s| !s.trim().is_empty()));
    match unit.mode {
        Mode::Pack => {
            let ok = target == CLIENT
                && unit.format == Format::Json
                && unit.entry.starts_with("assets/")
                && unit.entry.ends_with("/lang/en_us.json");
            if !ok {
                return Err(invalid(
                    "언어 팩은 클라이언트 모드의 언어 파일(assets/…/lang/en_us.json)만 담을 수 있어요.",
                ));
            }
            if project.loader.as_ref().map(|l| l.kind.as_str()) != Some("fabric")
                && project.loader.as_ref().map(|l| l.kind.as_str()) != Some("quilt")
            {
                return Err(invalid("언어 팩은 지금 Fabric·Quilt 클라이언트만 지원해요."));
            }
            unit.out.clear();
        }
        Mode::Patch => {
            check_path(&unit.out).map_err(invalid)?;
            let license = match &item.source {
                ItemSource::Modrinth { license, .. } | ItemSource::Dot { license, .. } => license.as_deref(),
                ItemSource::Local { .. } => None,
            };
            if !license_allows_patch(license) && !unit.permission {
                return Err(invalid(format!(
                    "이 프로젝트의 라이선스({})는 고친 파일을 다시 배포하는 것을 허락하지 않아요. 제작자에게 허락을 받았다면 확인란을 켜세요. 아니면 언어 팩이나 데이터 파일로 넣으세요.",
                    license.unwrap_or("알 수 없음")
                )));
            }
        }
        Mode::Data => {
            check_path(&unit.out).map_err(invalid)?;
            let reserved = if target == CLIENT {
                client_reserved(&unit.out)
            } else {
                project
                    .target(target)
                    .and_then(|t| server_reserved(&unit.out, t.software.name))
            };
            if let Some(why) = reserved {
                return Err(invalid(format!("{}: {why}", unit.out)));
            }
        }
    }
    let mut list = units(project_dir, item_id, target)?;
    list.retain(|u| u.entry != unit.entry);
    list.push(unit.clone());
    write_units(project_dir, item_id, target, list)?;
    Ok(unit)
}

pub fn remove(project_dir: &Path, item_id: &str, target: &str, entry: &str) -> Result<()> {
    let mut list = units(project_dir, item_id, target)?;
    list.retain(|u| u.entry != entry);
    write_units(project_dir, item_id, target, list)
}

pub fn find<'a>(
    project: &'a Project,
    item_id: &str,
    target: &str,
) -> Result<(&'a crate::project::Item, &'a Placement)> {
    let item = project
        .items
        .iter()
        .find(|i| i.id == item_id)
        .ok_or_else(|| Error::NotFound(item_id.to_owned()))?;
    let placement = item
        .placements
        .iter()
        .find(|p| p.target == target)
        .ok_or_else(|| Error::NotFound(format!("{item_id} on {target}")))?;
    Ok((item, placement))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorRow {
    pub key: String,
    pub source: String,
    /// Korean the jar already has for this key
    pub existing: Option<String>,
    /// The admin's translation
    pub value: Option<String>,
}

/// Rows for the editor: source text, the jar's own Korean, the admin's translation
pub fn editor(
    project: &Project,
    project_dir: &Path,
    item_id: &str,
    target: &str,
    entry: &str,
) -> Result<(Vec<EditorRow>, Option<Unit>)> {
    let (item, placement) = find(project, item_id, target)?;
    let jar = item_jar(project_dir, item, placement)?;
    let format = Format::of(entry).ok_or_else(|| invalid("not a text file"))?;
    let rows = parse(format, &read_entry(&jar, entry)?)?;
    let info = scan(&jar)?;
    let existing: HashMap<String, String> = info
        .candidates
        .iter()
        .find(|c| c.entry == entry)
        .and_then(|c| c.korean.clone())
        .and_then(|k| read_entry(&jar, &k).ok())
        .and_then(|t| parse(format, &t).ok())
        .map(|rows| rows.into_iter().map(|r| (r.key, r.source)).collect())
        .unwrap_or_default();
    let unit = units(project_dir, item_id, target)?
        .into_iter()
        .find(|u| u.entry == entry);
    let rows = rows
        .into_iter()
        .map(|r| EditorRow {
            existing: existing.get(&r.key).cloned(),
            value: unit
                .as_ref()
                .and_then(|u| u.strings.get(&r.key))
                .and_then(Value::as_str)
                .map(str::to_owned),
            key: r.key,
            source: r.source,
        })
        .collect();
    Ok((rows, unit))
}

// ---------------------------------------------------------------- AI-assisted translation

/// The original language file as it is in the jar, to hand to a translator or an LLM
pub fn source_file(project: &Project, project_dir: &Path, item_id: &str, target: &str, entry: &str) -> Result<(String, String)> {
    let (item, placement) = find(project, item_id, target)?;
    let jar = item_jar(project_dir, item, placement)?;
    Format::of(entry).ok_or_else(|| invalid("not a text file"))?;
    let text = read_entry(&jar, entry)?;
    let name = entry.rsplit('/').next().unwrap_or(entry).to_owned();
    Ok((name, text))
}

/// What a translated file brought back
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    /// key → translated text, only keys the original has and only non-empty values
    pub strings: Map<String, Value>,
    /// Keys whose text is still the same as the original (not translated)
    pub unchanged: Vec<String>,
    /// Keys in the uploaded file that the original does not have (ignored)
    pub unknown: Vec<String>,
    /// Keys of the original that the uploaded file does not have
    pub missing: Vec<String>,
}

/// Drops a Markdown code fence an LLM may wrap the file in (```json … ```)
pub(crate) fn strip_fence(text: &str) -> &str {
    let t = text.trim();
    let Some(rest) = t.strip_prefix("```") else { return text };
    let body = rest.split_once('\n').map_or("", |(_, b)| b);
    body.trim_end().strip_suffix("```").unwrap_or(body)
}

/// Reads an uploaded translation of `entry` (same format as the original) and matches it key by key
pub fn import(project: &Project, project_dir: &Path, item_id: &str, target: &str, entry: &str, text: &str) -> Result<Imported> {
    let (_, source) = source_file(project, project_dir, item_id, target, entry)?;
    let format = Format::of(entry).ok_or_else(|| invalid("not a text file"))?;
    match_translation(format, &source, text)
}

/// Matches an uploaded translation against the original text of the same format
pub fn match_translation(format: Format, source: &str, text: &str) -> Result<Imported> {
    let original = parse(format, source)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let uploaded = parse(format, strip_fence(text)).map_err(|e| invalid(format!("올린 파일을 {format:?} 형식으로 읽지 못했어요: {e}")))?;
    let by_key: HashMap<&str, &str> = uploaded.iter().map(|r| (r.key.as_str(), r.source.as_str())).collect();
    let known: std::collections::HashSet<&str> = original.iter().map(|r| r.key.as_str()).collect();
    let mut out = Imported { strings: Map::new(), unchanged: Vec::new(), unknown: Vec::new(), missing: Vec::new() };
    for row in &original {
        match by_key.get(row.key.as_str()) {
            None => out.missing.push(row.key.clone()),
            Some(v) if v.trim().is_empty() => out.missing.push(row.key.clone()),
            Some(v) if *v == row.source => out.unchanged.push(row.key.clone()),
            Some(v) => {
                out.strings.insert(row.key.clone(), Value::String((*v).to_owned()));
            }
        }
    }
    out.unknown = uploaded.iter().filter(|r| !known.contains(r.key.as_str())).map(|r| r.key.clone()).collect();
    Ok(out)
}

// ---------------------------------------------------------------- publish

/// A Korean settings or text file next to a mod or plugin
pub struct DataFile {
    pub target: String,
    pub path: String,
    pub bytes: Vec<u8>,
    /// The item it belongs to
    pub name: String,
    /// It holds text of a private file, so it is as private
    pub private: bool,
}

/// What localization adds to a publish
#[derive(Default)]
pub struct Output {
    /// (item id, target) → patched jar
    pub patched: HashMap<(String, String), Vec<u8>>,
    pub data: Vec<DataFile>,
    /// Client language pack
    pub pack: Option<Vec<u8>>,
}

pub fn output(project: &Project, project_dir: &Path) -> std::result::Result<Output, Vec<(String, String, String)>> {
    let mut out = Output::default();
    let mut problems = Vec::new();
    let mut pack_files: Vec<(String, Vec<u8>)> = Vec::new();
    for item in &project.items {
        for p in &item.placements {
            let list = match units(project_dir, &item.id, &p.target) {
                Ok(l) => l,
                Err(e) => {
                    problems.push((item.name.clone(), p.target.clone(), e.to_string()));
                    continue;
                }
            };
            if list.is_empty() {
                continue;
            }
            let jar = match item_jar(project_dir, item, p) {
                Ok(j) => j,
                Err(e) => {
                    problems.push((
                        item.name.clone(),
                        p.target.clone(),
                        format!("한글화할 원본을 받지 못했어요: {e}"),
                    ));
                    continue;
                }
            };
            let mut replace = Vec::new();
            for u in &list {
                let rendered = read_entry(&jar, &u.entry).and_then(|text| {
                    // keep the jar's own Korean for keys the admin did not touch
                    let mut strings = Map::new();
                    if u.format == Format::Json
                        && let Ok(ko) = read_entry(&jar, &u.entry.replace("en_us.json", "ko_kr.json"))
                        && let Ok(rows) = parse(Format::Json, &ko)
                    {
                        for r in rows {
                            strings.insert(r.key, Value::String(r.source));
                        }
                    }
                    for (k, v) in &u.strings {
                        strings.insert(k.clone(), v.clone());
                    }
                    render(u.format, &text, &strings)
                });
                let bytes = match rendered {
                    Ok(s) => s.into_bytes(),
                    Err(e) => {
                        problems.push((item.name.clone(), p.target.clone(), format!("{}: {e}", u.entry)));
                        continue;
                    }
                };
                match u.mode {
                    Mode::Pack => {
                        let to = u.entry.replace("en_us.json", "ko_kr.json");
                        if pack_files.iter().any(|(n, _)| *n == to) {
                            problems.push((
                                item.name.clone(),
                                p.target.clone(),
                                format!("{to}: 다른 모드도 같은 언어 파일을 써요"),
                            ));
                        } else {
                            pack_files.push((to, bytes));
                        }
                    }
                    Mode::Patch => replace.push((u.out.clone(), bytes)),
                    Mode::Data => out.data.push(DataFile {
                        target: p.target.clone(),
                        path: u.out.clone(),
                        bytes,
                        name: item.name.clone(),
                        private: item.private,
                    }),
                }
            }
            if !replace.is_empty() {
                match patch_jar(&jar, &replace) {
                    Ok(patched) => {
                        out.patched.insert((item.id.clone(), p.target.clone()), patched);
                    }
                    Err(e) => problems.push((item.name.clone(), p.target.clone(), e.to_string())),
                }
            }
        }
    }
    // texts prepared for many mods at once (crate::preload); a mod's own translation wins
    match crate::preload::texts_of(project_dir) {
        Ok(texts) if !texts.is_empty() => {
            if !matches!(project.loader.as_ref().map(|l| l.kind.as_str()), Some("fabric" | "quilt")) {
                problems.push(("한국어 팩".into(), CLIENT.into(), "언어 팩은 지금 Fabric·Quilt 클라이언트만 지원해요.".into()));
            }
            for (ns, strings) in texts {
                let to = format!("assets/{ns}/lang/{LANG}.json");
                if check_path(&to).is_err() {
                    continue;
                }
                let mut all: Map<String, Value> = strings.into_iter().map(|(k, v)| (k, Value::String(v))).collect();
                let at = pack_files.iter().position(|(n, _)| *n == to);
                if let Some(Ok(Value::Object(unit))) = at.map(|i| serde_json::from_slice(&pack_files[i].1)) {
                    all.extend(unit);
                }
                let bytes = serde_json::to_vec_pretty(&all).expect("json");
                match at {
                    Some(i) => pack_files[i].1 = bytes,
                    None => pack_files.push((to, bytes)),
                }
            }
        }
        Ok(_) => {}
        Err(e) => problems.push(("한국어 팩".into(), CLIENT.into(), e.to_string())),
    }
    if !pack_files.is_empty() {
        let has_fabric_api = project.items.iter().any(|i| {
            matches!(&i.source, ItemSource::Modrinth { slug, .. } if slug == "fabric-api")
                && i.placements.iter().any(|p| p.target == CLIENT)
        }) || project.modpack.iter().flat_map(|m| &m.provides).any(|p| p.project_id == FABRIC_API && p.side.client());
        if !has_fabric_api {
            problems.push((
                "한국어 팩".into(),
                CLIENT.into(),
                "언어 팩을 읽으려면 클라이언트에 Fabric API가 있어야 해요.".into(),
            ));
        }
        match language_pack(project, &pack_files) {
            Ok(b) => out.pack = Some(b),
            Err(e) => problems.push(("한국어 팩".into(), CLIENT.into(), e.to_string())),
        }
    }
    if problems.is_empty() { Ok(out) } else { Err(problems) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_keeps_only_translations() {
        let src = r#"{"a.b":"Hello","c":"World","n":1}"#;
        assert_eq!(parse(Format::Json, src).unwrap().len(), 2);
        let mut m = Map::new();
        m.insert("c".into(), "세계".into());
        let out: Value = serde_json::from_str(&render(Format::Json, src, &m).unwrap()).unwrap();
        assert_eq!(out, serde_json::json!({ "c": "세계" }));
    }

    #[test]
    fn properties_keep_layout_and_escape() {
        let src = "# comment\r\ngreeting = Hello \\\n  there\r\nother:value\r\nkey\\ with\\ space=x\n";
        let rows = parse(Format::Properties, src).unwrap();
        assert_eq!(
            rows[0],
            Row {
                key: "greeting".into(),
                source: "Hello there".into()
            }
        );
        assert_eq!(rows[2].key, "key with space");
        let mut m = Map::new();
        m.insert("greeting".into(), "안녕".into());
        let out = render(Format::Properties, src, &m).unwrap();
        assert!(
            out.starts_with("# comment\ngreeting=\\uc548\\ub155\nother:value"),
            "{out}"
        );
        assert_eq!(parse(Format::Properties, &out).unwrap()[0].source, "안녕");
    }

    #[test]
    fn yaml_strings_are_found_and_replaced() {
        let src = "# header\nprefix: '&8[&aShop&8] '\nmessages:\n  no-money: \"You don't have \\\"money\\\"\" # note\n  count: 5\n  enabled: true\n  lore:\n    - First line\n    - 'Second'\n  items:\n    - name: Sword\n      price: 10\n  long: |\n    block text\n    stays\nlast: plain text here\n";
        let rows = parse(Format::Yaml, src).unwrap();
        let keys: Vec<&str> = rows.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "prefix",
                "messages.no-money",
                "messages.lore[0]",
                "messages.lore[1]",
                "messages.items[0].name",
                "last"
            ]
        );
        assert_eq!(rows[1].source, "You don't have \"money\"");
        let mut m = Map::new();
        m.insert("messages.no-money".into(), "돈이 \"없어요\"".into());
        m.insert("messages.lore[0]".into(), "첫 줄".into());
        m.insert("messages.items[0].name".into(), "검".into());
        let out = render(Format::Yaml, src, &m).unwrap();
        assert!(out.contains("  no-money: \"돈이 \\\"없어요\\\"\" # note"), "{out}");
        assert!(out.contains("    - \"첫 줄\""));
        assert!(out.contains("    - name: \"검\"\n      price: 10"));
        assert!(out.contains("  long: |\n    block text"));
        let again = parse(Format::Yaml, &out).unwrap();
        assert_eq!(again[1].source, "돈이 \"없어요\"");
    }

    fn jar_of(files: &[(&str, &str)]) -> Vec<u8> {
        let list: Vec<(String, Vec<u8>)> = files
            .iter()
            .map(|(n, b)| ((*n).to_owned(), b.as_bytes().to_vec()))
            .collect();
        patch_jar(&empty_zip().unwrap(), &list).unwrap()
    }

    #[test]
    fn scans_mods_and_plugins() {
        let m = jar_of(&[
            ("fabric.mod.json", "{}"),
            ("assets/sodium/lang/en_us.json", r#"{"a":"A","b":"B"}"#),
            ("assets/sodium/lang/ko_kr.json", r#"{"a":"가"}"#),
            ("assets/sodium/textures/x.json", "{}"),
        ]);
        let info = scan(&m).unwrap();
        assert_eq!(info.candidates.len(), 1);
        assert_eq!(
            info.candidates[0].korean.as_deref(),
            Some("assets/sodium/lang/ko_kr.json")
        );
        let p = jar_of(&[
            ("plugin.yml", "name: EconomyShopGUI\nmain: x.Y\n"),
            ("config.yml", "enabled: true\nprefix: Shop\n"),
            ("lang/messages_en.yml", "hello: Hi\n"),
            ("lang/messages_ko.yml", "hello: 안녕\n"),
            (
                "lang/messages_de.yml",
                "hello: Hallo
",
            ),
            (
                "lang/zh_cn.yml",
                "hello: x
",
            ),
        ]);
        let info = scan(&p).unwrap();
        assert_eq!(info.plugin_name.as_deref(), Some("EconomyShopGUI"));
        let lang = info
            .candidates
            .iter()
            .find(|c| c.entry == "lang/messages_en.yml")
            .unwrap();
        assert!(lang.recommended);
        assert_eq!(lang.korean.as_deref(), Some("lang/messages_ko.yml"));
        assert_eq!(lang.data_path, "plugins/EconomyShopGUI/messages_ko.yml");
        assert!(
            info.candidates
                .iter()
                .any(|c| c.entry == "config.yml" && !c.recommended)
        );
        assert_eq!(info.candidates.len(), 2, "{:?}", info.candidates);
        assert_eq!(ko_variant("lang/en_US.yml").as_deref(), Some("lang/ko_KR.yml"));
        assert_eq!(ko_variant("lang/english.yml").as_deref(), Some("lang/korean.yml"));
        assert_eq!(ko_variant("lang/token.yml"), None);
        // the file an AI is asked to hand back: same extension, Korean name or `_KR`
        assert_eq!(lang.ai_file, "messages_ko.yml");
        assert_eq!(korean_file_name("assets/hud/lang/en_us.json"), "ko_kr.json");
        assert_eq!(korean_file_name("lang/en_US.properties"), "ko_KR.properties");
        assert_eq!(korean_file_name("config.yml"), "config_KR.yml");
        assert_eq!(korean_file_name("messages.lang"), "messages_KR.lang");
    }

    #[test]
    fn patches_jars_and_builds_the_language_pack() {
        let original = jar_of(&[("a.class", "x"), ("messages.yml", "hi: Hi\n")]);
        let patched = patch_jar(
            &original,
            &[("messages.yml".into(), "hi: \"안녕\"\n".as_bytes().to_vec())],
        )
        .unwrap();
        assert_eq!(read_entry(&patched, "messages.yml").unwrap(), "hi: \"안녕\"\n");
        assert_eq!(read_entry(&patched, "a.class").unwrap(), "x");
        assert_eq!(
            patch_jar(&original, &[("messages.yml".into(), b"x".to_vec())]).unwrap(),
            patch_jar(&original, &[("messages.yml".into(), b"x".to_vec())]).unwrap()
        );
        assert!(license_allows_patch(Some("LGPL-3.0-only")));
        assert!(license_allows_patch(Some("MIT")));
        assert!(!license_allows_patch(Some("LicenseRef-All-Rights-Reserved")));
        assert!(!license_allows_patch(None));
    }

    #[test]
    fn the_language_pack_is_read_before_and_after_every_mod() {
        let project = crate::classify::tests::network();
        let file = ("assets/a/lang/ko_kr.json".to_owned(), r#"{"k":"값"}"#.as_bytes().to_vec());
        let jar = language_pack(&project, std::slice::from_ref(&file)).unwrap();
        let id = |jar: &[u8]| {
            let v: Value = serde_json::from_str(&read_entry(jar, "fabric.mod.json").unwrap()).unwrap();
            (v["id"].as_str().unwrap().to_owned(), v["jars"][0]["file"].as_str().map(str::to_owned))
        };
        let (first, inner) = id(&jar);
        let mut zip = read_jar(&jar).unwrap();
        let mut last = Vec::new();
        std::io::Read::read_to_end(&mut zip.by_name(&inner.unwrap()).unwrap(), &mut last).unwrap();
        // the loader reads mods in the order of their ids
        for other in ["accessories", "cobblemon", "mega_showdown", "xaerominimap", "zoomify"] {
            assert!(first.as_str() < other && other < id(&last).0.as_str());
        }
        for j in [&jar, &last] {
            assert_eq!(read_entry(j, &file.0).unwrap().as_bytes(), file.1);
        }
        // a broken file of some mod ends its namespace: all texts are in the namespace read last, too
        let all: Value =
            serde_json::from_str(&read_entry(&last, &format!("assets/{LAST_NAMESPACE}/lang/ko_kr.json")).unwrap()).unwrap();
        assert_eq!(all, serde_json::json!({ "k": "값" }));
        let hash = LAST_NAMESPACE.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()));
        assert_eq!((hash ^ (hash >> 16)) & 0xffff, 0xffff);
    }

    #[test]
    fn an_llm_translation_is_matched_key_by_key() {
        let src = r#"{"a":"Hello %s","b":"World","c":"Exit"}"#;
        // fenced like a chat answer, one key left in English, one extra, one missing
        let back = "```json\n{\"a\":\"안녕 %s\",\"b\":\"World\",\"x\":\"?\"}\n```\n";
        let m = match_translation(Format::Json, src, back).unwrap();
        assert_eq!(m.strings, serde_json::from_str::<Map<String, Value>>(r#"{"a":"안녕 %s"}"#).unwrap());
        assert_eq!(m.unchanged, ["b"]);
        assert_eq!(m.unknown, ["x"]);
        assert_eq!(m.missing, ["c"]);

        let yml = "prefix: '&aShop'\nmessages:\n  bye: Bye\n";
        let back = "prefix: '&a상점'\nmessages:\n  bye: 잘 가요\n";
        let m = match_translation(Format::Yaml, yml, back).unwrap();
        assert_eq!(m.strings.len(), 2);
        assert_eq!(m.strings["messages.bye"], "잘 가요");
        assert!(match_translation(Format::Json, src, "not json").is_err());
    }
}
