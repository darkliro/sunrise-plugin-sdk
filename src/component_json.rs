use std::collections::BTreeMap;

use crate::component::{
    ClickEvent, Component, ComponentContent, DecorationState, HoverEvent, NamedColor, TextColor,
    TextDecorations,
};
use crate::error::{SdkError, SdkResult};
use crate::pdc::NamespacedKey;

pub const MAX_JSON_DEPTH: usize = 32;

pub fn to_mc_json(component: &Component) -> String {
    let mut out = String::new();
    write_component_json(component, &mut out);
    out
}

pub fn from_mc_json(input: &str) -> SdkResult<Component> {
    let mut parser = JsonParser::new(input);
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if !parser.is_eof() {
        return Err(SdkError::ParseError(format!(
            "unexpected trailing content at byte {}",
            parser.pos
        )));
    }
    component_from_json(&value, 0)
}

fn write_json_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn format_uuid_u128(id: u128) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (id >> 96) as u32,
        ((id >> 80) & 0xffff) as u16,
        ((id >> 64) & 0xffff) as u16,
        ((id >> 48) & 0xffff) as u16,
        (id & 0xffff_ffff_ffff) as u64,
    )
}

fn parse_uuid_u128(raw: &str) -> SdkResult<u128> {
    let hex: String = raw.chars().filter(|&c| c != '-').collect();
    if hex.len() != 32 {
        return Err(SdkError::ParseError(format!("invalid entity uuid: {raw}")));
    }
    u128::from_str_radix(&hex, 16)
        .map_err(|_| SdkError::ParseError(format!("invalid entity uuid: {raw}")))
}

struct ObjWriter<'a> {
    out: &'a mut String,
    first: bool,
}

impl<'a> ObjWriter<'a> {
    fn new(out: &'a mut String) -> Self {
        out.push('{');
        Self { out, first: true }
    }

    fn key(&mut self, name: &str) {
        if !self.first {
            self.out.push(',');
        }
        self.first = false;
        write_json_str(name, self.out);
        self.out.push(':');
    }

    fn str_field(&mut self, name: &str, value: &str) {
        self.key(name);
        write_json_str(value, self.out);
    }

    fn bool_field(&mut self, name: &str, value: bool) {
        self.key(name);
        self.out.push_str(if value { "true" } else { "false" });
    }

    fn u64_field(&mut self, name: &str, value: u64) {
        self.key(name);
        use std::fmt::Write as _;
        let _ = write!(self.out, "{value}");
    }

    fn finish(self) {
        self.out.push('}');
    }
}

fn write_decoration(w: &mut ObjWriter<'_>, name: &str, state: DecorationState) {
    match state {
        DecorationState::True => w.bool_field(name, true),
        DecorationState::False => w.bool_field(name, false),
        DecorationState::NotSet => {}
    }
}

fn write_component_json(c: &Component, out: &mut String) {
    let mut w = ObjWriter::new(out);

    match &c.kind {
        None => {
            w.str_field("text", &c.content);
        }
        Some(ComponentContent::Text(s)) => {
            w.str_field("text", s);
        }
        Some(ComponentContent::Translatable {
            key,
            fallback,
            args,
        }) => {
            w.str_field("translate", key);
            if let Some(fb) = fallback {
                w.str_field("fallback", fb);
            }
            if !args.is_empty() {
                w.key("with");
                w.out.push('[');
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        w.out.push(',');
                    }
                    write_component_json(arg, w.out);
                }
                w.out.push(']');
            }
        }
        Some(ComponentContent::Keybind(k)) => {
            w.str_field("keybind", k);
        }
        Some(ComponentContent::Score { name, objective }) => {
            w.key("score");
            let mut sw = ObjWriter::new(w.out);
            sw.str_field("name", name);
            sw.str_field("objective", objective);
            sw.finish();
        }
        Some(ComponentContent::Selector { pattern, separator }) => {
            w.str_field("selector", pattern);
            if let Some(sep) = separator {
                w.key("separator");
                write_component_json(sep, w.out);
            }
        }
    }

    if let Some(color) = c.color {
        match color {
            TextColor::Named(named) => w.str_field("color", named.name()),
            TextColor::Rgb(r, g, b) => {
                let hex = format!("#{r:02x}{g:02x}{b:02x}");
                w.str_field("color", &hex);
            }
        }
    }

    write_decoration(&mut w, "bold", c.decorations.bold);
    write_decoration(&mut w, "italic", c.decorations.italic);
    write_decoration(&mut w, "underlined", c.decorations.underlined);
    write_decoration(&mut w, "strikethrough", c.decorations.strikethrough);
    write_decoration(&mut w, "obfuscated", c.decorations.obfuscated);

    if let Some(ins) = &c.insertion {
        w.str_field("insertion", ins);
    }
    if let Some(font) = &c.font {
        w.str_field("font", &font.to_string());
    }

    if let Some(click) = &c.click_event {
        w.key("click_event");
        let mut cw = ObjWriter::new(w.out);
        match click {
            ClickEvent::RunCommand(cmd) => {
                cw.str_field("action", "run_command");
                cw.str_field("command", cmd);
            }
            ClickEvent::SuggestCommand(cmd) => {
                cw.str_field("action", "suggest_command");
                cw.str_field("command", cmd);
            }
            ClickEvent::OpenUrl(url) => {
                cw.str_field("action", "open_url");
                cw.str_field("url", url);
            }
            ClickEvent::CopyToClipboard(val) => {
                cw.str_field("action", "copy_to_clipboard");
                cw.str_field("value", val);
            }
            ClickEvent::ChangePage(page) => {
                cw.str_field("action", "change_page");
                cw.u64_field("page", u64::from(*page));
            }
        }
        cw.finish();
    }

    if let Some(hover) = &c.hover_event {
        w.key("hover_event");
        let mut hw = ObjWriter::new(w.out);
        match hover {
            HoverEvent::ShowText(inner) => {
                hw.str_field("action", "show_text");
                hw.key("value");
                write_component_json(inner, hw.out);
            }
            HoverEvent::ShowItem {
                id,
                count,
                components,
            } => {
                hw.str_field("action", "show_item");
                hw.str_field("id", &id.to_string());
                hw.u64_field("count", u64::from(*count));
                if let Some(comps) = components {
                    hw.str_field("components", comps);
                }
            }
            HoverEvent::ShowEntity { kind, id, name } => {
                hw.str_field("action", "show_entity");
                hw.str_field("type", &kind.to_string());
                hw.str_field("uuid", &format_uuid_u128(*id));
                if let Some(n) = name {
                    hw.key("name");
                    write_component_json(n, hw.out);
                }
            }
        }
        hw.finish();
    }

    if !c.children.is_empty() {
        w.key("extra");
        w.out.push('[');
        for (i, child) in c.children.iter().enumerate() {
            if i > 0 {
                w.out.push(',');
            }
            write_component_json(child, w.out);
        }
        w.out.push(']');
    }

    w.finish();
}

#[derive(Debug)]
enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

struct JsonParser<'a> {
    input: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input,
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_byte(&mut self, expected: u8) -> SdkResult<()> {
        match self.peek() {
            Some(b) if b == expected => {
                self.pos += 1;
                Ok(())
            }
            _ => Err(SdkError::ParseError(format!(
                "expected '{}' at byte {}",
                expected as char, self.pos
            ))),
        }
    }

    fn parse_value(&mut self, depth: usize) -> SdkResult<JsonValue> {
        if depth > MAX_JSON_DEPTH {
            return Err(SdkError::ParseError(format!(
                "JSON nesting depth exceeded maximum of {MAX_JSON_DEPTH}"
            )));
        }
        self.skip_ws();
        let b = self
            .peek()
            .ok_or_else(|| SdkError::ParseError("unexpected end of JSON input".to_string()))?;
        match b {
            b'"' => self.parse_string().map(JsonValue::String),
            b'{' => self.parse_object(depth + 1),
            b'[' => self.parse_array(depth + 1),
            b't' => self.parse_literal(b"true", JsonValue::Bool(true)),
            b'f' => self.parse_literal(b"false", JsonValue::Bool(false)),
            b'n' => self.parse_literal(b"null", JsonValue::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(SdkError::ParseError(format!(
                "unexpected byte '{}' at {}",
                b as char, self.pos
            ))),
        }
    }

    fn parse_literal(&mut self, lit: &[u8], val: JsonValue) -> SdkResult<JsonValue> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(SdkError::ParseError(format!(
                "invalid literal at byte {}",
                self.pos
            )))
        }
    }

    fn parse_number(&mut self) -> SdkResult<JsonValue> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == digits_start {
            return Err(SdkError::ParseError(format!(
                "invalid number at byte {start}"
            )));
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let frac_start = self.pos;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if self.pos == frac_start {
                return Err(SdkError::ParseError(format!(
                    "invalid number fraction at byte {start}"
                )));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if self.pos == exp_start {
                return Err(SdkError::ParseError(format!(
                    "invalid number exponent at byte {start}"
                )));
            }
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| SdkError::ParseError("invalid UTF-8 in number".to_string()))?;
        Ok(JsonValue::Number(raw.to_string()))
    }

    fn parse_hex4(&mut self) -> SdkResult<u16> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| SdkError::ParseError("truncated \\u escape".to_string()))?;
        let s = std::str::from_utf8(slice)
            .map_err(|_| SdkError::ParseError("invalid UTF-8 in \\u escape".to_string()))?;
        let val = u16::from_str_radix(s, 16)
            .map_err(|_| SdkError::ParseError(format!("invalid \\u escape: {s}")))?;
        self.pos += 4;
        Ok(val)
    }

    fn parse_string(&mut self) -> SdkResult<String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while !self.is_eof() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = self.peek().ok_or_else(|| {
                    SdkError::ParseError("unterminated escape sequence".to_string())
                })?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{08}'),
                    b'f' => out.push('\u{0C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return Err(SdkError::ParseError(
                                    "missing low surrogate in \\u escape".to_string(),
                                ));
                            }
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err(SdkError::ParseError(
                                    "invalid low surrogate in \\u escape".to_string(),
                                ));
                            }
                            let combined =
                                0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            let ch = char::from_u32(combined).ok_or_else(|| {
                                SdkError::ParseError("invalid unicode scalar".to_string())
                            })?;
                            out.push(ch);
                        } else {
                            let ch = char::from_u32(code as u32).ok_or_else(|| {
                                SdkError::ParseError("invalid unicode code point".to_string())
                            })?;
                            out.push(ch);
                        }
                    }
                    _ => {
                        return Err(SdkError::ParseError(format!(
                            "invalid escape '\\{}'",
                            esc as char
                        )));
                    }
                }
            } else if b < 0x20 {
                return Err(SdkError::ParseError(
                    "unescaped control character in JSON string".to_string(),
                ));
            } else {
                let start = self.pos;
                while let Some(&next) = self.bytes.get(self.pos) {
                    if next == b'"' || next == b'\\' || next < 0x20 {
                        break;
                    }
                    self.pos += 1;
                }
                if let Some(chunk) = self.input.get(start..self.pos) {
                    out.push_str(chunk);
                } else {
                    return Err(SdkError::ParseError(
                        "invalid UTF-8 boundary in JSON string".to_string(),
                    ));
                }
            }
        }
        Err(SdkError::ParseError("unterminated JSON string".to_string()))
    }

    fn parse_array(&mut self, depth: usize) -> SdkResult<JsonValue> {
        if depth > MAX_JSON_DEPTH {
            return Err(SdkError::ParseError(format!(
                "JSON nesting depth exceeded maximum of {MAX_JSON_DEPTH}"
            )));
        }
        self.expect_byte(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            let item = self.parse_value(depth)?;
            items.push(item);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => {
                    return Err(SdkError::ParseError(format!(
                        "expected ',' or ']' in array at byte {}",
                        self.pos
                    )));
                }
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> SdkResult<JsonValue> {
        if depth > MAX_JSON_DEPTH {
            return Err(SdkError::ParseError(format!(
                "JSON nesting depth exceeded maximum of {MAX_JSON_DEPTH}"
            )));
        }
        self.expect_byte(b'{')?;
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            self.expect_byte(b':')?;
            let val = self.parse_value(depth)?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(map));
                }
                _ => {
                    return Err(SdkError::ParseError(format!(
                        "expected ',' or '}}' in object at byte {}",
                        self.pos
                    )));
                }
            }
        }
    }
}

fn json_as_str<'a>(val: &'a JsonValue, field: &str) -> SdkResult<&'a str> {
    match val {
        JsonValue::String(s) => Ok(s.as_str()),
        _ => Err(SdkError::ParseError(format!(
            "expected string for field '{field}'"
        ))),
    }
}

fn json_as_bool(val: &JsonValue, field: &str) -> SdkResult<bool> {
    match val {
        JsonValue::Bool(b) => Ok(*b),
        _ => Err(SdkError::ParseError(format!(
            "expected boolean for field '{field}'"
        ))),
    }
}

fn json_as_u32(val: &JsonValue, field: &str) -> SdkResult<u32> {
    match val {
        JsonValue::Number(n) => n
            .parse::<u32>()
            .map_err(|_| SdkError::ParseError(format!("invalid u32 for field '{field}': {n}"))),
        JsonValue::String(s) => s
            .parse::<u32>()
            .map_err(|_| SdkError::ParseError(format!("invalid u32 for field '{field}': {s}"))),
        _ => Err(SdkError::ParseError(format!(
            "expected integer for field '{field}'"
        ))),
    }
}

fn json_as_u8(val: &JsonValue, field: &str) -> SdkResult<u8> {
    let n = json_as_u32(val, field)?;
    u8::try_from(n).map_err(|_| {
        SdkError::ParseError(format!("value out of u8 range for field '{field}': {n}"))
    })
}

fn component_from_json(value: &JsonValue, depth: usize) -> SdkResult<Component> {
    if depth > MAX_JSON_DEPTH {
        return Err(SdkError::ParseError(format!(
            "component nesting depth exceeded maximum of {MAX_JSON_DEPTH}"
        )));
    }
    match value {
        JsonValue::String(s) => Ok(Component::text(s.clone())),
        JsonValue::Bool(b) => Ok(Component::text(b.to_string())),
        JsonValue::Number(n) => Ok(Component::text(n.clone())),
        JsonValue::Null => Err(SdkError::ParseError(
            "null is not a valid chat component".to_string(),
        )),
        JsonValue::Array(items) => {
            if items.is_empty() {
                return Ok(Component::empty());
            }
            let mut root = component_from_json(&items[0], depth + 1)?;
            for item in &items[1..] {
                root.children.push(component_from_json(item, depth + 1)?);
            }
            Ok(root)
        }
        JsonValue::Object(map) => object_to_component(map, depth),
    }
}

fn object_to_component(map: &BTreeMap<String, JsonValue>, depth: usize) -> SdkResult<Component> {
    let mut comp = Component::empty();

    if let Some(v) = map.get("text") {
        comp.content = json_as_str(v, "text")?.to_string();
    } else if let Some(v) = map.get("translate") {
        let key = json_as_str(v, "translate")?.to_string();
        let fallback = match map.get("fallback") {
            Some(fb) => Some(json_as_str(fb, "fallback")?.to_string()),
            None => None,
        };
        let args = match map.get("with") {
            Some(JsonValue::Array(arr)) => {
                let mut parsed = Vec::with_capacity(arr.len());
                for item in arr {
                    parsed.push(component_from_json(item, depth + 1)?);
                }
                parsed
            }
            Some(_) => {
                return Err(SdkError::ParseError(
                    "expected array for field 'with'".to_string(),
                ));
            }
            None => Vec::new(),
        };
        comp.kind = Some(ComponentContent::Translatable {
            key,
            fallback,
            args,
        });
    } else if let Some(v) = map.get("keybind") {
        comp.kind = Some(ComponentContent::Keybind(
            json_as_str(v, "keybind")?.to_string(),
        ));
    } else if let Some(v) = map.get("score") {
        let score_map = match v {
            JsonValue::Object(m) => m,
            _ => {
                return Err(SdkError::ParseError(
                    "expected object for field 'score'".to_string(),
                ));
            }
        };
        let name = score_map
            .get("name")
            .ok_or_else(|| SdkError::ParseError("missing 'score.name'".to_string()))
            .and_then(|v| json_as_str(v, "score.name"))?
            .to_string();
        let objective = score_map
            .get("objective")
            .ok_or_else(|| SdkError::ParseError("missing 'score.objective'".to_string()))
            .and_then(|v| json_as_str(v, "score.objective"))?
            .to_string();
        comp.kind = Some(ComponentContent::Score { name, objective });
    } else if let Some(v) = map.get("selector") {
        let pattern = json_as_str(v, "selector")?.to_string();
        let separator = match map.get("separator") {
            Some(sep) => Some(Box::new(component_from_json(sep, depth + 1)?)),
            None => None,
        };
        comp.kind = Some(ComponentContent::Selector { pattern, separator });
    }

    if let Some(v) = map.get("color") {
        let raw = json_as_str(v, "color")?;
        let color = TextColor::from_hex(raw)
            .or_else(|| NamedColor::from_name(raw).map(TextColor::Named))
            .ok_or_else(|| SdkError::ParseError(format!("unknown color: {raw}")))?;
        comp.color = Some(color);
    }

    let mut dec = TextDecorations::default();
    if let Some(v) = map.get("bold") {
        dec.bold = DecorationState::from_bool(json_as_bool(v, "bold")?);
    }
    if let Some(v) = map.get("italic") {
        dec.italic = DecorationState::from_bool(json_as_bool(v, "italic")?);
    }
    if let Some(v) = map.get("underlined") {
        dec.underlined = DecorationState::from_bool(json_as_bool(v, "underlined")?);
    }
    if let Some(v) = map.get("strikethrough") {
        dec.strikethrough = DecorationState::from_bool(json_as_bool(v, "strikethrough")?);
    }
    if let Some(v) = map.get("obfuscated") {
        dec.obfuscated = DecorationState::from_bool(json_as_bool(v, "obfuscated")?);
    }
    comp.decorations = dec;

    if let Some(v) = map.get("insertion") {
        comp.insertion = Some(json_as_str(v, "insertion")?.to_string());
    }
    if let Some(v) = map.get("font") {
        let raw = json_as_str(v, "font")?;
        let key = NamespacedKey::parse(raw)
            .map_err(|_| SdkError::ParseError(format!("invalid font key: {raw}")))?;
        comp.font = Some(key);
    }

    if let Some(v) = map.get("click_event").or_else(|| map.get("clickEvent")) {
        comp.click_event = Some(parse_click_event(v)?);
    }
    if let Some(v) = map.get("hover_event").or_else(|| map.get("hoverEvent")) {
        comp.hover_event = Some(parse_hover_event(v, depth + 1)?);
    }

    if let Some(v) = map.get("extra") {
        match v {
            JsonValue::Array(arr) => {
                for item in arr {
                    comp.children.push(component_from_json(item, depth + 1)?);
                }
            }
            _ => {
                return Err(SdkError::ParseError(
                    "expected array for field 'extra'".to_string(),
                ));
            }
        }
    }

    Ok(comp)
}

fn parse_click_event(val: &JsonValue) -> SdkResult<ClickEvent> {
    let map = match val {
        JsonValue::Object(m) => m,
        _ => {
            return Err(SdkError::ParseError(
                "expected object for 'click_event'".to_string(),
            ));
        }
    };
    let action = map
        .get("action")
        .ok_or_else(|| SdkError::ParseError("missing 'click_event.action'".to_string()))
        .and_then(|v| json_as_str(v, "click_event.action"))?;

    match action {
        "run_command" => {
            let cmd = map
                .get("command")
                .or_else(|| map.get("value"))
                .ok_or_else(|| SdkError::ParseError("missing run_command value".to_string()))
                .and_then(|v| json_as_str(v, "command"))?;
            Ok(ClickEvent::RunCommand(cmd.to_string()))
        }
        "suggest_command" => {
            let cmd = map
                .get("command")
                .or_else(|| map.get("value"))
                .ok_or_else(|| SdkError::ParseError("missing suggest_command value".to_string()))
                .and_then(|v| json_as_str(v, "command"))?;
            Ok(ClickEvent::SuggestCommand(cmd.to_string()))
        }
        "open_url" => {
            let url = map
                .get("url")
                .or_else(|| map.get("value"))
                .ok_or_else(|| SdkError::ParseError("missing open_url value".to_string()))
                .and_then(|v| json_as_str(v, "url"))?;
            Ok(ClickEvent::OpenUrl(url.to_string()))
        }
        "copy_to_clipboard" => {
            let v = map
                .get("value")
                .ok_or_else(|| SdkError::ParseError("missing copy_to_clipboard value".to_string()))
                .and_then(|v| json_as_str(v, "value"))?;
            Ok(ClickEvent::CopyToClipboard(v.to_string()))
        }
        "change_page" => {
            let page_val = map
                .get("page")
                .or_else(|| map.get("value"))
                .ok_or_else(|| SdkError::ParseError("missing change_page value".to_string()))?;
            Ok(ClickEvent::ChangePage(json_as_u32(page_val, "page")?))
        }
        other => Err(SdkError::ParseError(format!(
            "unknown click_event action: {other}"
        ))),
    }
}

fn parse_hover_event(val: &JsonValue, depth: usize) -> SdkResult<HoverEvent> {
    let map = match val {
        JsonValue::Object(m) => m,
        _ => {
            return Err(SdkError::ParseError(
                "expected object for 'hover_event'".to_string(),
            ));
        }
    };
    let action = map
        .get("action")
        .ok_or_else(|| SdkError::ParseError("missing 'hover_event.action'".to_string()))
        .and_then(|v| json_as_str(v, "hover_event.action"))?;

    match action {
        "show_text" => {
            let inner = map
                .get("value")
                .or_else(|| map.get("contents"))
                .ok_or_else(|| SdkError::ParseError("missing show_text value".to_string()))?;
            Ok(HoverEvent::ShowText(Box::new(component_from_json(
                inner, depth,
            )?)))
        }
        "show_item" => {
            let item_map = match map.get("contents") {
                Some(JsonValue::Object(m)) => m,
                _ => map,
            };
            let id_raw = item_map
                .get("id")
                .ok_or_else(|| SdkError::ParseError("missing show_item id".to_string()))
                .and_then(|v| json_as_str(v, "id"))?;
            let id = NamespacedKey::parse(id_raw)
                .map_err(|_| SdkError::ParseError(format!("invalid item key: {id_raw}")))?;
            let count = match item_map.get("count") {
                Some(v) => json_as_u8(v, "count")?,
                None => 1,
            };
            let components = match item_map.get("components") {
                Some(v) => Some(json_as_str(v, "components")?.to_string()),
                None => None,
            };
            Ok(HoverEvent::ShowItem {
                id,
                count,
                components,
            })
        }
        "show_entity" => {
            let ent_map = match map.get("contents") {
                Some(JsonValue::Object(m)) => m,
                _ => map,
            };
            let kind_raw = ent_map
                .get("type")
                .or_else(|| ent_map.get("id").filter(|_| ent_map.contains_key("uuid")))
                .ok_or_else(|| SdkError::ParseError("missing show_entity type".to_string()))
                .and_then(|v| json_as_str(v, "type"))?;
            let kind = NamespacedKey::parse(kind_raw)
                .map_err(|_| SdkError::ParseError(format!("invalid entity type: {kind_raw}")))?;
            let uuid_raw = ent_map
                .get("uuid")
                .or_else(|| ent_map.get("id"))
                .ok_or_else(|| SdkError::ParseError("missing show_entity uuid".to_string()))
                .and_then(|v| json_as_str(v, "uuid"))?;
            let id = parse_uuid_u128(uuid_raw)?;
            let name = match ent_map.get("name") {
                Some(v) => Some(Box::new(component_from_json(v, depth)?)),
                None => None,
            };
            Ok(HoverEvent::ShowEntity { kind, id, name })
        }
        other => Err(SdkError::ParseError(format!(
            "unknown hover_event action: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_styled_text_and_children() {
        let font = NamespacedKey::minecraft("uniform");
        assert!(font.is_ok());
        if let Ok(font_key) = font {
            let comp = Component::text("Hello \"world\"\n")
                .color(TextColor::Rgb(0x12, 0xab, 0xef))
                .bold(true)
                .italic(false)
                .insertion("shift-click")
                .font(font_key)
                .click_event(ClickEvent::ChangePage(4))
                .hover_text(Component::text("Tooltip").color(TextColor::Named(NamedColor::Aqua)))
                .append(Component::text("Child").underlined(true));

            let json = to_mc_json(&comp);
            let parsed = from_mc_json(&json);
            assert_eq!(parsed, Ok(comp));
        }
    }

    #[test]
    fn roundtrip_all_content_kinds_and_hovers() {
        let tr = Component::translatable(
            "chat.type.text",
            Some("fallback".to_string()),
            vec![Component::text("Steve"), Component::text("Hi")],
        );
        assert_eq!(from_mc_json(&to_mc_json(&tr)), Ok(tr));

        let kb = Component::keybind("key.inventory").color(TextColor::Named(NamedColor::Gold));
        assert_eq!(from_mc_json(&to_mc_json(&kb)), Ok(kb));

        let sc = Component::score("@p", "deaths");
        assert_eq!(from_mc_json(&to_mc_json(&sc)), Ok(sc));

        let sel = Component::selector("@a", Some(Box::new(Component::text(", "))));
        assert_eq!(from_mc_json(&to_mc_json(&sel)), Ok(sel));

        if let Ok(item_key) = NamespacedKey::minecraft("diamond_sword") {
            let item_hover = Component::text("Sword").hover_event(HoverEvent::ShowItem {
                id: item_key,
                count: 1,
                components: Some("{damage:0}".to_string()),
            });
            assert_eq!(from_mc_json(&to_mc_json(&item_hover)), Ok(item_hover));
        }

        if let Ok(ent_key) = NamespacedKey::minecraft("zombie") {
            let ent_hover = Component::text("Zombie").hover_event(HoverEvent::ShowEntity {
                kind: ent_key,
                id: 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210,
                name: Some(Box::new(Component::text("Bob"))),
            });
            assert_eq!(from_mc_json(&to_mc_json(&ent_hover)), Ok(ent_hover));
        }
    }

    #[test]
    fn shorthand_string_and_array_parsing() {
        assert_eq!(from_mc_json("\"plain\""), Ok(Component::text("plain")));
        let arr = from_mc_json("[\"a\",{\"text\":\"b\",\"bold\":true}]");
        assert_eq!(
            arr,
            Ok(Component::text("a").append(Component::text("b").bold(true)))
        );
    }

    #[test]
    fn rejects_excessive_nesting_depth() {
        let mut deep = String::new();
        for _ in 0..=MAX_JSON_DEPTH + 2 {
            deep.push_str("{\"text\":\"x\",\"extra\":[");
        }
        deep.push_str("\"leaf\"");
        for _ in 0..=MAX_JSON_DEPTH + 2 {
            deep.push_str("]}");
        }
        let res = from_mc_json(&deep);
        assert!(matches!(res, Err(SdkError::ParseError(_))));
    }
}
