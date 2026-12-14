use crate::pdc::NamespacedKey;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum NamedColor {
    Black,
    DarkBlue,
    DarkGreen,
    DarkAqua,
    DarkRed,
    DarkPurple,
    Gold,
    Gray,
    DarkGray,
    Blue,
    Green,
    Aqua,
    Red,
    LightPurple,
    Yellow,
    White,
}

impl NamedColor {
    pub fn legacy_code(self) -> char {
        match self {
            Self::Black => '0',
            Self::DarkBlue => '1',
            Self::DarkGreen => '2',
            Self::DarkAqua => '3',
            Self::DarkRed => '4',
            Self::DarkPurple => '5',
            Self::Gold => '6',
            Self::Gray => '7',
            Self::DarkGray => '8',
            Self::Blue => '9',
            Self::Green => 'a',
            Self::Aqua => 'b',
            Self::Red => 'c',
            Self::LightPurple => 'd',
            Self::Yellow => 'e',
            Self::White => 'f',
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::DarkBlue => "dark_blue",
            Self::DarkGreen => "dark_green",
            Self::DarkAqua => "dark_aqua",
            Self::DarkRed => "dark_red",
            Self::DarkPurple => "dark_purple",
            Self::Gold => "gold",
            Self::Gray => "gray",
            Self::DarkGray => "dark_gray",
            Self::Blue => "blue",
            Self::Green => "green",
            Self::Aqua => "aqua",
            Self::Red => "red",
            Self::LightPurple => "light_purple",
            Self::Yellow => "yellow",
            Self::White => "white",
        }
    }

    pub fn from_legacy_code(code: char) -> Option<Self> {
        match code.to_ascii_lowercase() {
            '0' => Some(Self::Black),
            '1' => Some(Self::DarkBlue),
            '2' => Some(Self::DarkGreen),
            '3' => Some(Self::DarkAqua),
            '4' => Some(Self::DarkRed),
            '5' => Some(Self::DarkPurple),
            '6' => Some(Self::Gold),
            '7' => Some(Self::Gray),
            '8' => Some(Self::DarkGray),
            '9' => Some(Self::Blue),
            'a' => Some(Self::Green),
            'b' => Some(Self::Aqua),
            'c' => Some(Self::Red),
            'd' => Some(Self::LightPurple),
            'e' => Some(Self::Yellow),
            'f' => Some(Self::White),
            _ => None,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "black" => Some(Self::Black),
            "dark_blue" => Some(Self::DarkBlue),
            "dark_green" => Some(Self::DarkGreen),
            "dark_aqua" => Some(Self::DarkAqua),
            "dark_red" => Some(Self::DarkRed),
            "dark_purple" => Some(Self::DarkPurple),
            "gold" => Some(Self::Gold),
            "gray" | "grey" => Some(Self::Gray),
            "dark_gray" | "dark_grey" => Some(Self::DarkGray),
            "blue" => Some(Self::Blue),
            "green" => Some(Self::Green),
            "aqua" => Some(Self::Aqua),
            "red" => Some(Self::Red),
            "light_purple" => Some(Self::LightPurple),
            "yellow" => Some(Self::Yellow),
            "white" => Some(Self::White),
            _ => None,
        }
    }

    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Black => (0x00, 0x00, 0x00),
            Self::DarkBlue => (0x00, 0x00, 0xAA),
            Self::DarkGreen => (0x00, 0xAA, 0x00),
            Self::DarkAqua => (0x00, 0xAA, 0xAA),
            Self::DarkRed => (0xAA, 0x00, 0x00),
            Self::DarkPurple => (0xAA, 0x00, 0xAA),
            Self::Gold => (0xFF, 0xAA, 0x00),
            Self::Gray => (0xAA, 0xAA, 0xAA),
            Self::DarkGray => (0x55, 0x55, 0x55),
            Self::Blue => (0x55, 0x55, 0xFF),
            Self::Green => (0x55, 0xFF, 0x55),
            Self::Aqua => (0x55, 0xFF, 0xFF),
            Self::Red => (0xFF, 0x55, 0x55),
            Self::LightPurple => (0xFF, 0x55, 0xFF),
            Self::Yellow => (0xFF, 0xFF, 0x55),
            Self::White => (0xFF, 0xFF, 0xFF),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TextColor {
    Named(NamedColor),
    Rgb(u8, u8, u8),
}

impl TextColor {
    pub fn from_hex(hex: &str) -> Option<Self> {
        let stripped = hex.strip_prefix('#').unwrap_or(hex);
        if stripped.len() != 6 || !stripped.is_ascii() {
            return None;
        }
        let r = u8::from_str_radix(&stripped[0..2], 16).ok()?;
        let g = u8::from_str_radix(&stripped[2..4], 16).ok()?;
        let b = u8::from_str_radix(&stripped[4..6], 16).ok()?;
        Some(Self::Rgb(r, g, b))
    }

    pub fn to_rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Named(named) => named.rgb(),
            Self::Rgb(r, g, b) => (r, g, b),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum DecorationState {
    #[default]
    NotSet,
    False,
    True,
}

impl DecorationState {
    pub fn from_bool(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }

    pub fn merge_over(self, parent: Self) -> Self {
        match self {
            Self::NotSet => parent,
            explicit => explicit,
        }
    }

    pub fn is_true(self) -> bool {
        matches!(self, Self::True)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextDecorations {
    pub bold: DecorationState,
    pub italic: DecorationState,
    pub underlined: DecorationState,
    pub strikethrough: DecorationState,
    pub obfuscated: DecorationState,
}

impl TextDecorations {
    pub fn merge_over(&self, parent: &Self) -> Self {
        Self {
            bold: self.bold.merge_over(parent.bold),
            italic: self.italic.merge_over(parent.italic),
            underlined: self.underlined.merge_over(parent.underlined),
            strikethrough: self.strikethrough.merge_over(parent.strikethrough),
            obfuscated: self.obfuscated.merge_over(parent.obfuscated),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ClickEvent {
    RunCommand(String),
    SuggestCommand(String),
    OpenUrl(String),
    CopyToClipboard(String),
    ChangePage(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum HoverEvent {
    ShowText(Box<Component>),
    ShowItem {
        id: NamespacedKey,
        count: u8,
        components: Option<String>,
    },
    ShowEntity {
        kind: NamespacedKey,
        id: u128,
        name: Option<Box<Component>>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ComponentContent {
    Text(String),
    Translatable {
        key: String,
        fallback: Option<String>,
        args: Vec<Component>,
    },
    Keybind(String),
    Score {
        name: String,
        objective: String,
    },
    Selector {
        pattern: String,
        separator: Option<Box<Component>>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Component {
    pub content: String,
    pub kind: Option<ComponentContent>,
    pub color: Option<TextColor>,
    pub decorations: TextDecorations,
    pub click_event: Option<ClickEvent>,
    pub hover_event: Option<HoverEvent>,
    pub insertion: Option<String>,
    pub font: Option<NamespacedKey>,
    pub children: Vec<Component>,
}

impl Component {
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            ..Self::default()
        }
    }

    pub fn empty() -> Self {
        Self::default()
    }

    pub fn translatable(
        key: impl Into<String>,
        fallback: Option<String>,
        args: Vec<Component>,
    ) -> Self {
        Self {
            kind: Some(ComponentContent::Translatable {
                key: key.into(),
                fallback,
                args,
            }),
            ..Self::default()
        }
    }

    pub fn keybind(key: impl Into<String>) -> Self {
        Self {
            kind: Some(ComponentContent::Keybind(key.into())),
            ..Self::default()
        }
    }

    pub fn score(name: impl Into<String>, objective: impl Into<String>) -> Self {
        Self {
            kind: Some(ComponentContent::Score {
                name: name.into(),
                objective: objective.into(),
            }),
            ..Self::default()
        }
    }

    pub fn selector(pattern: impl Into<String>, separator: Option<Box<Component>>) -> Self {
        Self {
            kind: Some(ComponentContent::Selector {
                pattern: pattern.into(),
                separator,
            }),
            ..Self::default()
        }
    }

    pub fn color(mut self, color: TextColor) -> Self {
        self.color = Some(color);
        self
    }

    pub fn bold(mut self, value: bool) -> Self {
        self.decorations.bold = DecorationState::from_bool(value);
        self
    }

    pub fn italic(mut self, value: bool) -> Self {
        self.decorations.italic = DecorationState::from_bool(value);
        self
    }

    pub fn underlined(mut self, value: bool) -> Self {
        self.decorations.underlined = DecorationState::from_bool(value);
        self
    }

    pub fn strikethrough(mut self, value: bool) -> Self {
        self.decorations.strikethrough = DecorationState::from_bool(value);
        self
    }

    pub fn obfuscated(mut self, value: bool) -> Self {
        self.decorations.obfuscated = DecorationState::from_bool(value);
        self
    }

    pub fn click_event(mut self, event: ClickEvent) -> Self {
        self.click_event = Some(event);
        self
    }

    pub fn hover_event(mut self, event: HoverEvent) -> Self {
        self.hover_event = Some(event);
        self
    }

    pub fn hover_text(mut self, text: Component) -> Self {
        self.hover_event = Some(HoverEvent::ShowText(Box::new(text)));
        self
    }

    pub fn insertion(mut self, insertion: impl Into<String>) -> Self {
        self.insertion = Some(insertion.into());
        self
    }

    pub fn font(mut self, font: NamespacedKey) -> Self {
        self.font = Some(font);
        self
    }

    pub fn append(mut self, child: Component) -> Self {
        self.children.push(child);
        self
    }

    pub fn to_plain_text(&self) -> String {
        let mut out = String::new();
        self.write_plain_text(&mut out);
        out
    }

    fn write_plain_text(&self, out: &mut String) {
        match &self.kind {
            None => out.push_str(&self.content),
            Some(ComponentContent::Text(s)) => out.push_str(s),
            Some(ComponentContent::Translatable { key, fallback, .. }) => {
                out.push_str(fallback.as_deref().unwrap_or(key));
            }
            Some(ComponentContent::Keybind(k)) => out.push_str(k),
            Some(ComponentContent::Score { name, objective }) => {
                out.push_str(name);
                out.push(':');
                out.push_str(objective);
            }
            Some(ComponentContent::Selector { pattern, .. }) => out.push_str(pattern),
        }
        for child in &self.children {
            child.write_plain_text(out);
        }
    }

    pub fn from_legacy(input: &str) -> Component {
        let chars: Vec<char> = input.chars().collect();
        let mut segments: Vec<Component> = Vec::new();
        let mut buf = String::new();
        let mut current_color: Option<TextColor> = None;
        let mut current_decorations = TextDecorations::default();

        let flush = |buf: &mut String,
                     segments: &mut Vec<Component>,
                     color: Option<TextColor>,
                     decorations: TextDecorations| {
            if !buf.is_empty() {
                segments.push(Component {
                    content: std::mem::take(buf),
                    color,
                    decorations,
                    ..Component::default()
                });
            }
        };

        let mut i = 0;
        while i < chars.len() {
            let ch = chars[i];
            if (ch == '§' || ch == '&') && i + 1 < chars.len() {
                let next = chars[i + 1];

                // &#RRGGBB or §#RRGGBB
                if next == '#' && i + 7 < chars.len() {
                    let hex: String = chars[i + 2..i + 8].iter().collect();
                    if let Some(color) = TextColor::from_hex(&hex) {
                        flush(&mut buf, &mut segments, current_color, current_decorations);
                        current_color = Some(color);
                        current_decorations = TextDecorations::default();
                        i += 8;
                        continue;
                    }
                }

                // §x§R§R§G§G§B§B or &x&R&R&G&G&B&B
                if next.eq_ignore_ascii_case(&'x') && i + 13 < chars.len() {
                    let mut hex = String::with_capacity(6);
                    let mut valid = true;
                    for k in 0..6 {
                        let sep = chars[i + 2 + k * 2];
                        let digit = chars[i + 3 + k * 2];
                        if (sep == '§' || sep == '&') && digit.is_ascii_hexdigit() {
                            hex.push(digit);
                        } else {
                            valid = false;
                            break;
                        }
                    }
                    if valid && let Some(color) = TextColor::from_hex(&hex) {
                        flush(&mut buf, &mut segments, current_color, current_decorations);
                        current_color = Some(color);
                        current_decorations = TextDecorations::default();
                        i += 14;
                        continue;
                    }
                }

                if let Some(named) = NamedColor::from_legacy_code(next) {
                    flush(&mut buf, &mut segments, current_color, current_decorations);
                    current_color = Some(TextColor::Named(named));
                    current_decorations = TextDecorations::default();
                    i += 2;
                    continue;
                }

                match next.to_ascii_lowercase() {
                    'k' => {
                        flush(&mut buf, &mut segments, current_color, current_decorations);
                        current_decorations.obfuscated = DecorationState::True;
                        i += 2;
                        continue;
                    }
                    'l' => {
                        flush(&mut buf, &mut segments, current_color, current_decorations);
                        current_decorations.bold = DecorationState::True;
                        i += 2;
                        continue;
                    }
                    'm' => {
                        flush(&mut buf, &mut segments, current_color, current_decorations);
                        current_decorations.strikethrough = DecorationState::True;
                        i += 2;
                        continue;
                    }
                    'n' => {
                        flush(&mut buf, &mut segments, current_color, current_decorations);
                        current_decorations.underlined = DecorationState::True;
                        i += 2;
                        continue;
                    }
                    'o' => {
                        flush(&mut buf, &mut segments, current_color, current_decorations);
                        current_decorations.italic = DecorationState::True;
                        i += 2;
                        continue;
                    }
                    'r' => {
                        flush(&mut buf, &mut segments, current_color, current_decorations);
                        current_color = None;
                        current_decorations = TextDecorations::default();
                        i += 2;
                        continue;
                    }
                    _ => {}
                }
            }

            buf.push(ch);
            i += 1;
        }

        flush(&mut buf, &mut segments, current_color, current_decorations);
        collapse_segments(segments)
    }

    pub fn to_legacy(&self) -> String {
        let mut out = String::new();
        let mut emitted = LegacyEmitState::default();
        self.write_legacy(None, TextDecorations::default(), &mut emitted, &mut out);
        out
    }

    fn write_legacy(
        &self,
        parent_color: Option<TextColor>,
        parent_decorations: TextDecorations,
        emitted: &mut LegacyEmitState,
        out: &mut String,
    ) {
        let eff_color = self.color.or(parent_color);
        let eff_decorations = self.decorations.merge_over(&parent_decorations);

        let text = match &self.kind {
            None => self.content.as_str(),
            Some(ComponentContent::Text(s)) => s.as_str(),
            Some(ComponentContent::Translatable { key, fallback, .. }) => {
                fallback.as_deref().unwrap_or(key.as_str())
            }
            Some(ComponentContent::Keybind(k)) => k.as_str(),
            Some(ComponentContent::Selector { pattern, .. }) => pattern.as_str(),
            Some(ComponentContent::Score { .. }) => "",
        };

        if !text.is_empty() {
            let eff_bold = eff_decorations.bold.is_true();
            let eff_italic = eff_decorations.italic.is_true();
            let eff_underlined = eff_decorations.underlined.is_true();
            let eff_strikethrough = eff_decorations.strikethrough.is_true();
            let eff_obfuscated = eff_decorations.obfuscated.is_true();

            let needs_reset = (emitted.color.is_some() && eff_color.is_none())
                || (emitted.bold && !eff_bold)
                || (emitted.italic && !eff_italic)
                || (emitted.underlined && !eff_underlined)
                || (emitted.strikethrough && !eff_strikethrough)
                || (emitted.obfuscated && !eff_obfuscated);

            if needs_reset {
                out.push_str("§r");
                *emitted = LegacyEmitState::default();
            }

            if eff_color != emitted.color
                && let Some(color) = eff_color
            {
                write_legacy_color(color, out);
                emitted.color = Some(color);
                // Legacy color codes reset active decorations in Minecraft.
                emitted.bold = false;
                emitted.italic = false;
                emitted.underlined = false;
                emitted.strikethrough = false;
                emitted.obfuscated = false;
            }

            if eff_bold && !emitted.bold {
                out.push_str("§l");
                emitted.bold = true;
            }
            if eff_italic && !emitted.italic {
                out.push_str("§o");
                emitted.italic = true;
            }
            if eff_underlined && !emitted.underlined {
                out.push_str("§n");
                emitted.underlined = true;
            }
            if eff_strikethrough && !emitted.strikethrough {
                out.push_str("§m");
                emitted.strikethrough = true;
            }
            if eff_obfuscated && !emitted.obfuscated {
                out.push_str("§k");
                emitted.obfuscated = true;
            }

            out.push_str(text);
        }

        for child in &self.children {
            child.write_legacy(eff_color, eff_decorations, emitted, out);
        }
    }

    pub fn from_minimessage(input: &str) -> Component {
        let mut segments: Vec<Component> = Vec::new();
        let mut stack: Vec<MiniTag> = Vec::new();
        let mut buf = String::new();
        let chars: Vec<char> = input.chars().collect();
        let mut i = 0;

        while i < chars.len() {
            if chars[i] == '\\'
                && i + 1 < chars.len()
                && (chars[i + 1] == '<' || chars[i + 1] == '\\')
            {
                buf.push(chars[i + 1]);
                i += 2;
                continue;
            }

            if chars[i] == '<'
                && let Some(close_idx) = find_tag_end(&chars, i + 1)
            {
                let raw_tag: String = chars[i + 1..close_idx].iter().collect();
                if let Some(action) = parse_minimessage_tag(&raw_tag) {
                    match action {
                        TagAction::Newline => {
                            buf.push('\n');
                        }
                        TagAction::Emit(kind) => {
                            flush_minimessage_buf(&mut buf, &stack, &mut segments);
                            let (color, decorations, click_event, hover_event, _) =
                                resolve_minimessage_style(&stack);
                            segments.push(Component {
                                kind: Some(kind),
                                color,
                                decorations,
                                click_event,
                                hover_event,
                                ..Component::default()
                            });
                        }
                        TagAction::Reset => {
                            flush_minimessage_buf(&mut buf, &stack, &mut segments);
                            stack.clear();
                        }
                        TagAction::Open(tag) => {
                            flush_minimessage_buf(&mut buf, &stack, &mut segments);
                            stack.push(tag);
                        }
                        TagAction::Close(kind) => {
                            flush_minimessage_buf(&mut buf, &stack, &mut segments);
                            if let Some(pos) = stack.iter().rposition(|t| t.matches_close(&kind)) {
                                stack.remove(pos);
                            }
                        }
                    }
                    i = close_idx + 1;
                    continue;
                }
            }

            buf.push(chars[i]);
            i += 1;
        }

        flush_minimessage_buf(&mut buf, &stack, &mut segments);
        collapse_segments(segments)
    }
}

#[derive(Default)]
struct LegacyEmitState {
    color: Option<TextColor>,
    bold: bool,
    italic: bool,
    underlined: bool,
    strikethrough: bool,
    obfuscated: bool,
}

fn write_legacy_color(color: TextColor, out: &mut String) {
    match color {
        TextColor::Named(named) => {
            out.push('§');
            out.push(named.legacy_code());
        }
        TextColor::Rgb(r, g, b) => {
            let hex = format!("{r:02x}{g:02x}{b:02x}");
            out.push_str("§x");
            for ch in hex.chars() {
                out.push('§');
                out.push(ch);
            }
        }
    }
}

fn collapse_segments(mut segments: Vec<Component>) -> Component {
    match segments.len() {
        0 => Component::empty(),
        1 => segments.remove(0),
        _ => Component {
            children: segments,
            ..Component::empty()
        },
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum DecorationKind {
    Bold,
    Italic,
    Underlined,
    Strikethrough,
    Obfuscated,
}

#[derive(Clone, Debug)]
enum MiniTag {
    Color(TextColor, String),
    Decoration(DecorationKind, bool),
    Gradient(Vec<(u8, u8, u8)>),
    Rainbow { reversed: bool, phase: f64 },
    Transition(TextColor),
    Click(ClickEvent),
    Hover(HoverEvent),
}

#[derive(Clone, Debug)]
enum CloseKind {
    Color(String),
    AnyColor,
    Decoration(DecorationKind, bool),
    Gradient,
    Rainbow,
    Transition,
    Click,
    Hover,
}

enum TagAction {
    Open(MiniTag),
    Close(CloseKind),
    Emit(ComponentContent),
    Newline,
    Reset,
}

impl MiniTag {
    fn matches_close(&self, kind: &CloseKind) -> bool {
        match (self, kind) {
            (Self::Color(_, name), CloseKind::Color(target)) => name == target,
            (Self::Color(_, _), CloseKind::AnyColor) => true,
            (Self::Decoration(d1, neg1), CloseKind::Decoration(d2, neg2)) => {
                d1 == d2 && neg1 == neg2
            }
            (Self::Gradient(_), CloseKind::Gradient) => true,
            (Self::Rainbow { .. }, CloseKind::Rainbow) => true,
            (Self::Transition(_), CloseKind::Transition) => true,
            (Self::Click(_), CloseKind::Click) => true,
            (Self::Hover(_), CloseKind::Hover) => true,
            _ => false,
        }
    }
}

fn find_tag_end(chars: &[char], start: usize) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut i = start;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = quote {
            if ch == '\\' && i + 1 < chars.len() {
                i += 2;
                continue;
            }
            if ch == q {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == '>' {
            return Some(i);
        } else if ch == '<' {
            return None;
        }
        i += 1;
    }
    None
}

fn parse_decoration_name(name: &str) -> Option<DecorationKind> {
    match name {
        "bold" | "b" => Some(DecorationKind::Bold),
        "italic" | "i" | "em" => Some(DecorationKind::Italic),
        "underlined" | "u" => Some(DecorationKind::Underlined),
        "strikethrough" | "st" => Some(DecorationKind::Strikethrough),
        "obfuscated" | "obf" => Some(DecorationKind::Obfuscated),
        _ => None,
    }
}

fn unquote(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn split_tag_args(s: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            if ch == '\\'
                && let Some(next) = chars.next()
            {
                cur.push(next);
                continue;
            }
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == ':' {
            args.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    args.push(cur);
    args
}

fn parse_color_token(token: &str) -> Option<TextColor> {
    TextColor::from_hex(token).or_else(|| NamedColor::from_name(token).map(TextColor::Named))
}

fn parse_minimessage_tag(raw: &str) -> Option<TagAction> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(closing) = trimmed.strip_prefix('/') {
        let lower = closing.to_ascii_lowercase();
        if lower == "gradient" {
            return Some(TagAction::Close(CloseKind::Gradient));
        }
        if lower == "rainbow" {
            return Some(TagAction::Close(CloseKind::Rainbow));
        }
        if lower == "transition" {
            return Some(TagAction::Close(CloseKind::Transition));
        }
        if lower == "click" {
            return Some(TagAction::Close(CloseKind::Click));
        }
        if lower == "hover" {
            return Some(TagAction::Close(CloseKind::Hover));
        }
        if lower == "color" || lower == "colour" || lower == "c" {
            return Some(TagAction::Close(CloseKind::AnyColor));
        }
        if let Some(neg) = lower.strip_prefix('!')
            && let Some(dec) = parse_decoration_name(neg)
        {
            return Some(TagAction::Close(CloseKind::Decoration(dec, true)));
        }
        if let Some(dec) = parse_decoration_name(&lower) {
            return Some(TagAction::Close(CloseKind::Decoration(dec, false)));
        }
        if NamedColor::from_name(&lower).is_some() || TextColor::from_hex(&lower).is_some() {
            return Some(TagAction::Close(CloseKind::Color(lower)));
        }
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower == "reset" {
        return Some(TagAction::Reset);
    }
    if lower == "br" || lower == "newline" {
        return Some(TagAction::Newline);
    }
    if lower == "rainbow" {
        return Some(TagAction::Open(MiniTag::Rainbow {
            reversed: false,
            phase: 0.0,
        }));
    }
    if let Some(rest) = lower.strip_prefix("rainbow:") {
        let (reversed, num_part) = match rest.strip_prefix('!') {
            Some(r) => (true, r),
            None => (false, rest),
        };
        let phase = if num_part.is_empty() {
            0.0
        } else {
            num_part.parse::<f64>().ok()?
        };
        return Some(TagAction::Open(MiniTag::Rainbow { reversed, phase }));
    }

    if let Some(neg) = lower.strip_prefix('!')
        && let Some(dec) = parse_decoration_name(neg)
    {
        return Some(TagAction::Open(MiniTag::Decoration(dec, true)));
    }

    if let Some(dec) = parse_decoration_name(&lower) {
        return Some(TagAction::Open(MiniTag::Decoration(dec, false)));
    }

    if let Some(named) = NamedColor::from_name(&lower) {
        return Some(TagAction::Open(MiniTag::Color(
            TextColor::Named(named),
            lower,
        )));
    }

    if lower.starts_with('#')
        && let Some(rgb) = TextColor::from_hex(&lower)
    {
        return Some(TagAction::Open(MiniTag::Color(rgb, lower)));
    }

    if let Some(rest) = trimmed.strip_prefix("gradient:") {
        let mut stops = Vec::new();
        for part in rest.split(':') {
            let color = parse_color_token(part)?;
            stops.push(color.to_rgb());
        }
        if stops.len() >= 2 {
            return Some(TagAction::Open(MiniTag::Gradient(stops)));
        }
        return None;
    }

    if let Some(rest) = trimmed.strip_prefix("transition:") {
        let parts: Vec<&str> = rest.split(':').collect();
        if parts.len() < 2 {
            return None;
        }
        let (color_parts, phase) = if parts.len() >= 3
            && let Ok(p) = parts[parts.len() - 1].parse::<f64>()
        {
            (&parts[..parts.len() - 1], p)
        } else {
            (parts.as_slice(), 0.0)
        };
        let mut stops = Vec::with_capacity(color_parts.len());
        for part in color_parts {
            stops.push(parse_color_token(part)?.to_rgb());
        }
        if stops.len() < 2 {
            return None;
        }
        let t = phase.clamp(0.0, 1.0);
        let (r, g, b) = interpolate_gradient(&stops, t);
        return Some(TagAction::Open(MiniTag::Transition(TextColor::Rgb(
            r, g, b,
        ))));
    }

    if let Some(rest) = trimmed.strip_prefix("key:") {
        let key = unquote(rest);
        if key.is_empty() {
            return None;
        }
        return Some(TagAction::Emit(ComponentContent::Keybind(key)));
    }

    if let Some(rest) = trimmed
        .strip_prefix("lang:")
        .or_else(|| trimmed.strip_prefix("translate:"))
        .or_else(|| trimmed.strip_prefix("tr:"))
    {
        let args = split_tag_args(rest);
        let key = args.first()?.clone();
        if key.is_empty() {
            return None;
        }
        let extra_args = args[1..]
            .iter()
            .map(|a| Component::from_minimessage(a))
            .collect();
        return Some(TagAction::Emit(ComponentContent::Translatable {
            key,
            fallback: None,
            args: extra_args,
        }));
    }

    if let Some(rest) = trimmed.strip_prefix("selector:") {
        let args = split_tag_args(rest);
        let pattern = args.first()?.clone();
        if pattern.is_empty() {
            return None;
        }
        let separator = args
            .get(1)
            .map(|s| Box::new(Component::from_minimessage(s)));
        return Some(TagAction::Emit(ComponentContent::Selector {
            pattern,
            separator,
        }));
    }

    if let Some(rest) = trimmed.strip_prefix("click:") {
        let (action, value) = rest.split_once(':')?;
        let value = unquote(value);
        let event = match action.to_ascii_lowercase().as_str() {
            "run_command" => ClickEvent::RunCommand(value),
            "suggest_command" => ClickEvent::SuggestCommand(value),
            "open_url" => ClickEvent::OpenUrl(value),
            "copy_to_clipboard" => ClickEvent::CopyToClipboard(value),
            "change_page" => ClickEvent::ChangePage(value.parse::<u32>().ok()?),
            _ => return None,
        };
        return Some(TagAction::Open(MiniTag::Click(event)));
    }

    if let Some(rest) = trimmed.strip_prefix("hover:") {
        let (action, value) = rest.split_once(':')?;
        if action.eq_ignore_ascii_case("show_text") {
            let parsed = Component::from_minimessage(&unquote(value));
            return Some(TagAction::Open(MiniTag::Hover(HoverEvent::ShowText(
                Box::new(parsed),
            ))));
        }
        return None;
    }

    None
}

fn interpolate_gradient(stops: &[(u8, u8, u8)], t: f64) -> (u8, u8, u8) {
    if stops.is_empty() {
        return (255, 255, 255);
    }
    if stops.len() == 1 || t <= 0.0 {
        return stops[0];
    }
    if t >= 1.0 {
        return stops[stops.len() - 1];
    }
    let scaled = t * (stops.len() - 1) as f64;
    let idx = (scaled.floor() as usize).min(stops.len() - 2);
    let local_t = scaled - idx as f64;
    let (r1, g1, b1) = stops[idx];
    let (r2, g2, b2) = stops[idx + 1];
    let lerp = |a: u8, b: u8| -> u8 {
        ((a as f64) + (b as f64 - a as f64) * local_t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (lerp(r1, r2), lerp(g1, g2), lerp(b1, b2))
}

fn hsv_to_rgb(hue_deg: f64) -> (u8, u8, u8) {
    let h = hue_deg.rem_euclid(360.0) / 60.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    let (r, g, b) = if h < 1.0 {
        (1.0, x, 0.0)
    } else if h < 2.0 {
        (x, 1.0, 0.0)
    } else if h < 3.0 {
        (0.0, 1.0, x)
    } else if h < 4.0 {
        (0.0, x, 1.0)
    } else if h < 5.0 {
        (x, 0.0, 1.0)
    } else {
        (1.0, 0.0, x)
    };
    (
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    )
}

enum ColorEffect<'a> {
    Gradient(&'a [(u8, u8, u8)]),
    Rainbow { reversed: bool, phase: f64 },
}

fn resolve_minimessage_style(
    stack: &[MiniTag],
) -> (
    Option<TextColor>,
    TextDecorations,
    Option<ClickEvent>,
    Option<HoverEvent>,
    Option<ColorEffect<'_>>,
) {
    let mut color: Option<TextColor> = None;
    let mut decorations = TextDecorations::default();
    let mut click_event: Option<ClickEvent> = None;
    let mut hover_event: Option<HoverEvent> = None;
    let mut effect: Option<ColorEffect<'_>> = None;

    for tag in stack {
        match tag {
            MiniTag::Color(c, _) | MiniTag::Transition(c) => {
                color = Some(*c);
                effect = None;
            }
            MiniTag::Decoration(kind, negated) => {
                let state = if *negated {
                    DecorationState::False
                } else {
                    DecorationState::True
                };
                match kind {
                    DecorationKind::Bold => decorations.bold = state,
                    DecorationKind::Italic => decorations.italic = state,
                    DecorationKind::Underlined => decorations.underlined = state,
                    DecorationKind::Strikethrough => decorations.strikethrough = state,
                    DecorationKind::Obfuscated => decorations.obfuscated = state,
                }
            }
            MiniTag::Gradient(stops) => {
                effect = Some(ColorEffect::Gradient(stops.as_slice()));
            }
            MiniTag::Rainbow { reversed, phase } => {
                effect = Some(ColorEffect::Rainbow {
                    reversed: *reversed,
                    phase: *phase,
                });
            }
            MiniTag::Click(event) => {
                click_event = Some(event.clone());
            }
            MiniTag::Hover(event) => {
                hover_event = Some(event.clone());
            }
        }
    }

    (color, decorations, click_event, hover_event, effect)
}

fn flush_minimessage_buf(buf: &mut String, stack: &[MiniTag], segments: &mut Vec<Component>) {
    if buf.is_empty() {
        return;
    }
    let text = std::mem::take(buf);
    let (color, decorations, click_event, hover_event, effect) = resolve_minimessage_style(stack);

    match effect {
        Some(ColorEffect::Gradient(stops)) => {
            let chars: Vec<char> = text.chars().collect();
            let len = chars.len();
            for (idx, ch) in chars.into_iter().enumerate() {
                let t = if len <= 1 {
                    0.0
                } else {
                    idx as f64 / (len - 1) as f64
                };
                let (r, g, b) = interpolate_gradient(stops, t);
                segments.push(Component {
                    content: ch.to_string(),
                    color: Some(TextColor::Rgb(r, g, b)),
                    decorations,
                    click_event: click_event.clone(),
                    hover_event: hover_event.clone(),
                    ..Component::default()
                });
            }
        }
        Some(ColorEffect::Rainbow { reversed, phase }) => {
            let chars: Vec<char> = text.chars().collect();
            let len = chars.len();
            for (idx, ch) in chars.into_iter().enumerate() {
                let frac = if len <= 1 {
                    0.0
                } else {
                    idx as f64 / len as f64
                };
                let dir = if reversed { -1.0 } else { 1.0 };
                let hue = (phase + dir * frac * 360.0).rem_euclid(360.0);
                let (r, g, b) = hsv_to_rgb(hue);
                segments.push(Component {
                    content: ch.to_string(),
                    color: Some(TextColor::Rgb(r, g, b)),
                    decorations,
                    click_event: click_event.clone(),
                    hover_event: hover_event.clone(),
                    ..Component::default()
                });
            }
        }
        None => {
            segments.push(Component {
                content: text,
                color,
                decorations,
                click_event,
                hover_event,
                ..Component::default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_color_roundtrips_and_rgb() {
        let all = [
            (NamedColor::Black, '0', "black", (0x00, 0x00, 0x00)),
            (NamedColor::DarkBlue, '1', "dark_blue", (0x00, 0x00, 0xAA)),
            (NamedColor::DarkGreen, '2', "dark_green", (0x00, 0xAA, 0x00)),
            (NamedColor::DarkAqua, '3', "dark_aqua", (0x00, 0xAA, 0xAA)),
            (NamedColor::DarkRed, '4', "dark_red", (0xAA, 0x00, 0x00)),
            (
                NamedColor::DarkPurple,
                '5',
                "dark_purple",
                (0xAA, 0x00, 0xAA),
            ),
            (NamedColor::Gold, '6', "gold", (0xFF, 0xAA, 0x00)),
            (NamedColor::Gray, '7', "gray", (0xAA, 0xAA, 0xAA)),
            (NamedColor::DarkGray, '8', "dark_gray", (0x55, 0x55, 0x55)),
            (NamedColor::Blue, '9', "blue", (0x55, 0x55, 0xFF)),
            (NamedColor::Green, 'a', "green", (0x55, 0xFF, 0x55)),
            (NamedColor::Aqua, 'b', "aqua", (0x55, 0xFF, 0xFF)),
            (NamedColor::Red, 'c', "red", (0xFF, 0x55, 0x55)),
            (
                NamedColor::LightPurple,
                'd',
                "light_purple",
                (0xFF, 0x55, 0xFF),
            ),
            (NamedColor::Yellow, 'e', "yellow", (0xFF, 0xFF, 0x55)),
            (NamedColor::White, 'f', "white", (0xFF, 0xFF, 0xFF)),
        ];

        for (color, code, name, rgb) in all {
            assert_eq!(color.legacy_code(), code);
            assert_eq!(color.name(), name);
            assert_eq!(NamedColor::from_legacy_code(code), Some(color));
            assert_eq!(
                NamedColor::from_legacy_code(code.to_ascii_uppercase()),
                Some(color)
            );
            assert_eq!(NamedColor::from_name(name), Some(color));
            assert_eq!(color.rgb(), rgb);
        }
        assert_eq!(NamedColor::from_name("grey"), Some(NamedColor::Gray));
        assert_eq!(
            NamedColor::from_name("dark_grey"),
            Some(NamedColor::DarkGray)
        );
        assert_eq!(NamedColor::from_legacy_code('z'), None);
        assert_eq!(NamedColor::from_name("magenta"), None);
    }

    #[test]
    fn text_color_from_hex_and_to_rgb() {
        assert_eq!(
            TextColor::from_hex("#ff0088"),
            Some(TextColor::Rgb(0xff, 0x00, 0x88))
        );
        assert_eq!(
            TextColor::from_hex("00AAFF"),
            Some(TextColor::Rgb(0x00, 0xaa, 0xff))
        );
        assert_eq!(TextColor::from_hex("#fff"), None);
        assert_eq!(TextColor::from_hex("#zzzzzz"), None);
        assert_eq!(
            TextColor::Named(NamedColor::Red).to_rgb(),
            (0xff, 0x55, 0x55)
        );
        assert_eq!(TextColor::Rgb(1, 2, 3).to_rgb(), (1, 2, 3));
    }

    #[test]
    fn decoration_tri_state_inheritance() {
        let parent_true = TextDecorations {
            bold: DecorationState::True,
            ..Default::default()
        };
        let parent_false = TextDecorations {
            bold: DecorationState::False,
            ..Default::default()
        };
        let child_not_set = TextDecorations::default();
        let child_false = TextDecorations {
            bold: DecorationState::False,
            ..Default::default()
        };
        let child_true = TextDecorations {
            bold: DecorationState::True,
            ..Default::default()
        };

        assert_eq!(
            child_not_set.merge_over(&parent_true).bold,
            DecorationState::True
        );
        assert_eq!(
            child_false.merge_over(&parent_true).bold,
            DecorationState::False
        );
        assert_eq!(
            child_true.merge_over(&parent_false).bold,
            DecorationState::True
        );
        assert_eq!(
            child_not_set.merge_over(&TextDecorations::default()).bold,
            DecorationState::NotSet
        );
        assert!(
            !child_not_set
                .merge_over(&TextDecorations::default())
                .bold
                .is_true()
        );
    }

    #[test]
    fn builder_and_plain_text() {
        let comp = Component::text("Hello ")
            .color(TextColor::Named(NamedColor::Gold))
            .bold(true)
            .italic(false)
            .click_event(ClickEvent::RunCommand("/help".to_string()))
            .hover_text(Component::text("Click me"))
            .append(Component::text("World").underlined(true));

        assert_eq!(comp.to_plain_text(), "Hello World");
        assert_eq!(comp.decorations.bold, DecorationState::True);
        assert_eq!(comp.decorations.italic, DecorationState::False);
        assert_eq!(comp.children.len(), 1);
    }

    #[test]
    fn legacy_roundtrip_oracles() {
        let c1 = Component::from_legacy("&c&lHello &rWorld");
        assert_eq!(c1.to_plain_text(), "Hello World");
        assert_eq!(c1.to_legacy(), "§c§lHello §rWorld");

        let c2 = Component::from_legacy("§x§f§f§0§0§8§8Pink");
        assert_eq!(c2.to_plain_text(), "Pink");
        assert_eq!(c2.color, Some(TextColor::Rgb(0xff, 0x00, 0x88)));
        assert_eq!(c2.to_legacy(), "§x§f§f§0§0§8§8Pink");

        let c3 = Component::from_legacy("Plain text");
        assert_eq!(c3.to_plain_text(), "Plain text");
        assert_eq!(c3.to_legacy(), "Plain text");

        let c4 = Component::from_legacy("&#112233Hex");
        assert_eq!(c4.to_plain_text(), "Hex");
        assert_eq!(c4.color, Some(TextColor::Rgb(0x11, 0x22, 0x33)));
    }

    #[test]
    fn minimessage_closing_bold_and_color() {
        let c1 = Component::from_minimessage("<bold>hi</bold> there");
        assert_eq!(c1.to_plain_text(), "hi there");
        assert_eq!(c1.children.len(), 2);
        assert_eq!(c1.children[0].content, "hi");
        assert_eq!(c1.children[0].decorations.bold, DecorationState::True);
        assert_eq!(c1.children[1].content, " there");
        assert_eq!(c1.children[1].decorations.bold, DecorationState::NotSet);

        let c2 = Component::from_minimessage("<red>err</red> ok");
        assert_eq!(c2.to_plain_text(), "err ok");
        assert_eq!(c2.children.len(), 2);
        assert_eq!(
            c2.children[0].color,
            Some(TextColor::Named(NamedColor::Red))
        );
        assert_eq!(c2.children[1].color, None);
    }

    #[test]
    fn minimessage_negated_decoration_and_reset() {
        let c = Component::from_minimessage("<bold>on <!bold>off</!bold> on</bold>");
        assert_eq!(c.to_plain_text(), "on off on");
        assert_eq!(c.children.len(), 3);
        assert_eq!(c.children[0].content, "on ");
        assert_eq!(c.children[0].decorations.bold, DecorationState::True);
        assert_eq!(c.children[1].content, "off");
        assert_eq!(c.children[1].decorations.bold, DecorationState::False);
        assert_eq!(c.children[2].content, " on");
        assert_eq!(c.children[2].decorations.bold, DecorationState::True);

        let r = Component::from_minimessage("<red><bold>a<reset>b");
        assert_eq!(r.to_plain_text(), "ab");
        assert_eq!(r.children[0].color, Some(TextColor::Named(NamedColor::Red)));
        assert_eq!(r.children[1].color, None);
        assert_eq!(r.children[1].decorations.bold, DecorationState::NotSet);
    }

    #[test]
    fn minimessage_gradient_and_escaping() {
        let g = Component::from_minimessage("<gradient:#ff0000:#0000ff>ABC</gradient>");
        assert_eq!(g.to_plain_text(), "ABC");
        assert_eq!(g.children.len(), 3);
        assert_eq!(g.children[0].color, Some(TextColor::Rgb(0xff, 0x00, 0x00)));
        assert_eq!(g.children[2].color, Some(TextColor::Rgb(0x00, 0x00, 0xff)));

        let esc = Component::from_minimessage("\\<red>not red");
        assert_eq!(esc.to_plain_text(), "<red>not red");
        assert_eq!(esc.color, None);
    }

    #[test]
    fn minimessage_click_and_hover() {
        let c = Component::from_minimessage(
            "<click:run_command:'/say hi'><hover:show_text:'<green>tip'>Click</hover></click>",
        );
        assert_eq!(c.to_plain_text(), "Click");
        assert_eq!(
            c.click_event,
            Some(ClickEvent::RunCommand("/say hi".to_string()))
        );
        assert_eq!(
            c.hover_event,
            Some(HoverEvent::ShowText(Box::new(
                Component::text("tip").color(TextColor::Named(NamedColor::Green))
            )))
        );
    }

    #[test]
    fn content_constructors_and_metadata() {
        let tr = Component::translatable(
            "chat.type.text",
            Some("<%s> %s".to_string()),
            vec![Component::text("Alice"), Component::text("Hi")],
        );
        assert_eq!(tr.to_plain_text(), "<%s> %s");
        assert!(matches!(
            tr.kind,
            Some(ComponentContent::Translatable { .. })
        ));

        let kb = Component::keybind("key.jump");
        assert_eq!(kb.to_plain_text(), "key.jump");

        let sc = Component::score("Alice", "kills");
        assert_eq!(sc.to_plain_text(), "Alice:kills");

        let sel = Component::selector("@a", Some(Box::new(Component::text(", "))));
        assert_eq!(sel.to_plain_text(), "@a");

        let font = NamespacedKey::minecraft("uniform");
        assert!(font.is_ok());
        if let Ok(font_key) = font {
            let styled = Component::text("Styled")
                .insertion("insert_me")
                .font(font_key.clone())
                .click_event(ClickEvent::ChangePage(3));
            assert_eq!(styled.insertion.as_deref(), Some("insert_me"));
            assert_eq!(styled.font, Some(font_key));
            assert_eq!(styled.click_event, Some(ClickEvent::ChangePage(3)));
        }
    }

    #[test]
    fn minimessage_v2_tags() {
        let rb = Component::from_minimessage("<rainbow>ABC</rainbow>");
        assert_eq!(rb.to_plain_text(), "ABC");
        assert_eq!(rb.children.len(), 3);
        assert_ne!(rb.children[0].color, rb.children[1].color);

        let tr = Component::from_minimessage("<transition:#000000:#ffffff:0.5>mid</transition>");
        assert_eq!(tr.to_plain_text(), "mid");
        assert_eq!(tr.color, Some(TextColor::Rgb(128, 128, 128)));

        let kb = Component::from_minimessage("<gold><key:key.jump></gold>");
        assert_eq!(
            kb.kind,
            Some(ComponentContent::Keybind("key.jump".to_string()))
        );
        assert_eq!(kb.color, Some(TextColor::Named(NamedColor::Gold)));

        let lang = Component::from_minimessage("<lang:block.minecraft.stone>");
        assert_eq!(
            lang.kind,
            Some(ComponentContent::Translatable {
                key: "block.minecraft.stone".to_string(),
                fallback: None,
                args: Vec::new(),
            })
        );

        let sel = Component::from_minimessage("<selector:@p>");
        assert_eq!(
            sel.kind,
            Some(ComponentContent::Selector {
                pattern: "@p".to_string(),
                separator: None,
            })
        );

        let br = Component::from_minimessage("line1<br>line2<newline>line3");
        assert_eq!(br.to_plain_text(), "line1\nline2\nline3");
    }
}
