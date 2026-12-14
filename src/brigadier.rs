use std::collections::BTreeMap;
use std::fmt;

use crate::component::{NamedColor, TextColor};
use crate::error::{SdkError, SdkResult};
use crate::pdc::NamespacedKey;
use crate::spatial::{BlockPos, Location, Vec3};
use crate::world_services::GameMode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandParseError {
    pub message: String,
    pub cursor: usize,
}

impl CommandParseError {
    pub fn new(message: impl Into<String>, cursor: usize) -> Self {
        Self {
            message: message.into(),
            cursor,
        }
    }
}

impl fmt::Display for CommandParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at position {}", self.message, self.cursor)
    }
}

impl std::error::Error for CommandParseError {}

impl From<CommandParseError> for SdkError {
    fn from(err: CommandParseError) -> Self {
        SdkError::ParseError(err.to_string())
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum CoordAxis {
    Absolute(f64),
    Relative(f64),
    Local(f64),
}

impl CoordAxis {
    pub fn parse(token: &str, cursor: usize) -> Result<Self, CommandParseError> {
        if token.is_empty() {
            return Err(CommandParseError::new("expected coordinate", cursor));
        }
        if let Some(rest) = token.strip_prefix('~') {
            if rest.is_empty() {
                return Ok(Self::Relative(0.0));
            }
            let val = parse_finite_f64(rest, cursor)?;
            return Ok(Self::Relative(val));
        }
        if let Some(rest) = token.strip_prefix('^') {
            if rest.is_empty() {
                return Ok(Self::Local(0.0));
            }
            let val = parse_finite_f64(rest, cursor)?;
            return Ok(Self::Local(val));
        }
        let val = parse_finite_f64(token, cursor)?;
        Ok(Self::Absolute(val))
    }

    pub fn resolve(self, origin: f64) -> f64 {
        match self {
            Self::Absolute(v) => v,
            Self::Relative(d) | Self::Local(d) => origin + d,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockPositionArg {
    pub x: CoordAxis,
    pub y: CoordAxis,
    pub z: CoordAxis,
}

impl BlockPositionArg {
    pub const fn new(x: CoordAxis, y: CoordAxis, z: CoordAxis) -> Self {
        Self { x, y, z }
    }

    pub fn resolve(&self, origin: Vec3) -> BlockPos {
        BlockPos::new(
            self.x.resolve(origin.x).floor() as i32,
            self.y.resolve(origin.y).floor() as i32,
            self.z.resolve(origin.z).floor() as i32,
        )
    }

    pub fn resolve_from_location(&self, origin: &Location) -> SdkResult<Vec3> {
        let local_count = [self.x, self.y, self.z]
            .into_iter()
            .filter(|axis| matches!(axis, CoordAxis::Local(_)))
            .count();

        if local_count > 0 && local_count < 3 {
            return Err(SdkError::ParseError(
                "cannot mix local (^) and absolute/relative coordinates".to_string(),
            ));
        }

        if let (CoordAxis::Local(dx), CoordAxis::Local(dy), CoordAxis::Local(dz)) =
            (self.x, self.y, self.z)
        {
            let yaw = (origin.yaw as f64).to_radians();
            let pitch = (origin.pitch as f64).to_radians();
            let (sin_yaw, cos_yaw) = yaw.sin_cos();
            let (sin_pitch, cos_pitch) = pitch.sin_cos();

            let forward = Vec3::new(-sin_yaw * cos_pitch, -sin_pitch, cos_yaw * cos_pitch);
            let up = Vec3::new(-sin_yaw * sin_pitch, cos_pitch, cos_yaw * sin_pitch);
            let left = Vec3::new(
                up.y * forward.z - up.z * forward.y,
                up.z * forward.x - up.x * forward.z,
                up.x * forward.y - up.y * forward.x,
            );

            return Ok(Vec3::new(
                origin.x + left.x * dx + up.x * dy + forward.x * dz,
                origin.y + left.y * dx + up.y * dy + forward.y * dz,
                origin.z + left.z * dx + up.z * dy + forward.z * dz,
            ));
        }

        Ok(Vec3::new(
            self.x.resolve(origin.x),
            self.y.resolve(origin.y),
            self.z.resolve(origin.z),
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum EntitySelectorKind {
    NearestPlayer,
    AllPlayers,
    RandomPlayer,
    AllEntities,
    SelfEntity,
    PlayerName(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntitySelector {
    pub kind: EntitySelectorKind,
    pub filters: BTreeMap<String, String>,
}

impl EntitySelector {
    pub fn new(kind: EntitySelectorKind) -> Self {
        Self {
            kind,
            filters: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ArgumentType {
    Bool,
    Integer { min: i32, max: i32 },
    Float { min: f32, max: f32 },
    Double { min: f64, max: f64 },
    Word,
    QuotedString,
    GreedyString,
    EntitySelector,
    BlockPosition,
    Angle,
    GameMode,
    NamespacedKey,
    TimeTicks,
    Color,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ParsedArg {
    Bool(bool),
    Integer(i32),
    Float(f32),
    Double(f64),
    Word(String),
    QuotedString(String),
    GreedyString(String),
    EntitySelector(EntitySelector),
    BlockPosition(BlockPositionArg),
    Angle(CoordAxis),
    GameMode(GameMode),
    NamespacedKey(NamespacedKey),
    TimeTicks(u64),
    Color(TextColor),
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ParsedArgs {
    values: BTreeMap<String, ParsedArg>,
}

impl ParsedArgs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, name: impl Into<String>, value: ParsedArg) -> Option<ParsedArg> {
        self.values.insert(name.into(), value)
    }

    pub fn get(&self, name: &str) -> Option<&ParsedArg> {
        self.values.get(name)
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn get_bool(&self, name: &str) -> Option<bool> {
        match self.values.get(name) {
            Some(ParsedArg::Bool(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn get_i32(&self, name: &str) -> Option<i32> {
        match self.values.get(name) {
            Some(ParsedArg::Integer(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn get_f32(&self, name: &str) -> Option<f32> {
        match self.values.get(name) {
            Some(ParsedArg::Float(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        match self.values.get(name) {
            Some(ParsedArg::Double(v)) => Some(*v),
            Some(ParsedArg::Float(v)) => Some(f64::from(*v)),
            _ => None,
        }
    }

    pub fn get_str(&self, name: &str) -> Option<&str> {
        match self.values.get(name) {
            Some(ParsedArg::Word(s) | ParsedArg::QuotedString(s) | ParsedArg::GreedyString(s)) => {
                Some(s.as_str())
            }
            _ => None,
        }
    }

    pub fn get_selector(&self, name: &str) -> Option<&EntitySelector> {
        match self.values.get(name) {
            Some(ParsedArg::EntitySelector(sel)) => Some(sel),
            _ => None,
        }
    }

    pub fn get_block_pos(&self, name: &str) -> Option<BlockPositionArg> {
        match self.values.get(name) {
            Some(ParsedArg::BlockPosition(pos)) => Some(*pos),
            _ => None,
        }
    }

    pub fn get_angle(&self, name: &str) -> Option<CoordAxis> {
        match self.values.get(name) {
            Some(ParsedArg::Angle(angle)) => Some(*angle),
            _ => None,
        }
    }

    pub fn get_game_mode(&self, name: &str) -> Option<GameMode> {
        match self.values.get(name) {
            Some(ParsedArg::GameMode(gm)) => Some(*gm),
            _ => None,
        }
    }

    pub fn get_key(&self, name: &str) -> Option<&NamespacedKey> {
        match self.values.get(name) {
            Some(ParsedArg::NamespacedKey(key)) => Some(key),
            _ => None,
        }
    }

    pub fn get_time_ticks(&self, name: &str) -> Option<u64> {
        match self.values.get(name) {
            Some(ParsedArg::TimeTicks(ticks)) => Some(*ticks),
            _ => None,
        }
    }

    pub fn get_color(&self, name: &str) -> Option<TextColor> {
        match self.values.get(name) {
            Some(ParsedArg::Color(color)) => Some(*color),
            _ => None,
        }
    }
}

pub fn parse_arg(
    ty: &ArgumentType,
    input: &str,
    cursor: usize,
) -> Result<(ParsedArg, usize), CommandParseError> {
    if cursor > input.len() || !input.is_char_boundary(cursor) {
        return Err(CommandParseError::new("cursor out of bounds", cursor));
    }
    let start = skip_whitespace(input, cursor);
    if start >= input.len() {
        return Err(CommandParseError::new("expected argument", start));
    }

    match ty {
        ArgumentType::Bool => {
            let (tok, end) = read_word(input, start)?;
            match tok {
                "true" => Ok((ParsedArg::Bool(true), end)),
                "false" => Ok((ParsedArg::Bool(false), end)),
                _ => Err(CommandParseError::new(
                    format!("invalid boolean '{tok}'"),
                    start,
                )),
            }
        }
        ArgumentType::Integer { min, max } => {
            let (tok, end) = read_word(input, start)?;
            let val = tok
                .parse::<i32>()
                .map_err(|_| CommandParseError::new(format!("invalid integer '{tok}'"), start))?;
            if val < *min || val > *max {
                return Err(CommandParseError::new(
                    format!("integer {val} out of range {min}..={max}"),
                    start,
                ));
            }
            Ok((ParsedArg::Integer(val), end))
        }
        ArgumentType::Float { min, max } => {
            let (tok, end) = read_word(input, start)?;
            let val = tok
                .parse::<f32>()
                .map_err(|_| CommandParseError::new(format!("invalid float '{tok}'"), start))?;
            if !val.is_finite() {
                return Err(CommandParseError::new(
                    format!("float '{tok}' must be finite"),
                    start,
                ));
            }
            if val < *min || val > *max {
                return Err(CommandParseError::new(
                    format!("float {val} out of range {min}..={max}"),
                    start,
                ));
            }
            Ok((ParsedArg::Float(val), end))
        }
        ArgumentType::Double { min, max } => {
            let (tok, end) = read_word(input, start)?;
            let val = parse_finite_f64(tok, start)?;
            if val < *min || val > *max {
                return Err(CommandParseError::new(
                    format!("double {val} out of range {min}..={max}"),
                    start,
                ));
            }
            Ok((ParsedArg::Double(val), end))
        }
        ArgumentType::Word => {
            let (tok, end) = read_word(input, start)?;
            Ok((ParsedArg::Word(tok.to_owned()), end))
        }
        ArgumentType::QuotedString => {
            let (val, end) = read_quoted_string(input, start)?;
            Ok((ParsedArg::QuotedString(val), end))
        }
        ArgumentType::GreedyString => {
            let rest = &input[start..];
            Ok((ParsedArg::GreedyString(rest.to_owned()), input.len()))
        }
        ArgumentType::EntitySelector => {
            let (sel, end) = parse_entity_selector(input, start)?;
            Ok((ParsedArg::EntitySelector(sel), end))
        }
        ArgumentType::BlockPosition => {
            let (x_tok, c1) = read_word(input, start)?;
            let x = CoordAxis::parse(x_tok, start)?;
            let y_start = skip_whitespace(input, c1);
            let (y_tok, c2) = read_word(input, y_start)?;
            let y = CoordAxis::parse(y_tok, y_start)?;
            let z_start = skip_whitespace(input, c2);
            let (z_tok, c3) = read_word(input, z_start)?;
            let z = CoordAxis::parse(z_tok, z_start)?;
            Ok((ParsedArg::BlockPosition(BlockPositionArg::new(x, y, z)), c3))
        }
        ArgumentType::Angle => {
            let (tok, end) = read_word(input, start)?;
            let axis = CoordAxis::parse(tok, start)?;
            if matches!(axis, CoordAxis::Local(_)) {
                return Err(CommandParseError::new(
                    "local coordinates are not allowed for angle",
                    start,
                ));
            }
            Ok((ParsedArg::Angle(axis), end))
        }
        ArgumentType::GameMode => {
            let (tok, end) = read_word(input, start)?;
            let gm = GameMode::from_name(tok).ok_or_else(|| {
                CommandParseError::new(format!("invalid game mode '{tok}'"), start)
            })?;
            Ok((ParsedArg::GameMode(gm), end))
        }
        ArgumentType::NamespacedKey => {
            let (tok, end) = read_word(input, start)?;
            let key = NamespacedKey::parse(tok).map_err(|_| {
                CommandParseError::new(format!("invalid namespaced key '{tok}'"), start)
            })?;
            Ok((ParsedArg::NamespacedKey(key), end))
        }
        ArgumentType::TimeTicks => {
            let (tok, end) = read_word(input, start)?;
            let ticks = parse_time_ticks(tok, start)?;
            Ok((ParsedArg::TimeTicks(ticks), end))
        }
        ArgumentType::Color => {
            let (tok, end) = read_word(input, start)?;
            let color = parse_color(tok, start)?;
            Ok((ParsedArg::Color(color), end))
        }
    }
}

fn skip_whitespace(input: &str, mut cursor: usize) -> usize {
    for (offset, ch) in input[cursor..].char_indices() {
        if !ch.is_ascii_whitespace() {
            cursor += offset;
            return cursor;
        }
    }
    input.len()
}

fn read_word(input: &str, start: usize) -> Result<(&str, usize), CommandParseError> {
    if start >= input.len() {
        return Err(CommandParseError::new("expected token", start));
    }
    let slice = &input[start..];
    let end = slice
        .char_indices()
        .find(|(_, ch)| ch.is_ascii_whitespace())
        .map_or(input.len(), |(offset, _)| start + offset);
    if end == start {
        return Err(CommandParseError::new("expected token", start));
    }
    Ok((&input[start..end], end))
}

fn read_quoted_string(input: &str, start: usize) -> Result<(String, usize), CommandParseError> {
    let slice = &input[start..];
    let Some(quote) = slice.chars().next() else {
        return Err(CommandParseError::new("expected string", start));
    };
    if quote != '"' && quote != '\'' {
        let (word, end) = read_word(input, start)?;
        return Ok((word.to_owned(), end));
    }

    let mut out = String::new();
    let mut escaped = false;
    let mut chars = slice[quote.len_utf8()..].char_indices();
    for (offset, ch) in &mut chars {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            let end = start + quote.len_utf8() + offset + ch.len_utf8();
            return Ok((out, end));
        } else {
            out.push(ch);
        }
    }
    Err(CommandParseError::new("unterminated quoted string", start))
}

fn parse_entity_selector(
    input: &str,
    start: usize,
) -> Result<(EntitySelector, usize), CommandParseError> {
    let slice = &input[start..];
    let Some(rest) = slice.strip_prefix('@') else {
        let (name, end) = read_word(input, start)?;
        return Ok((
            EntitySelector::new(EntitySelectorKind::PlayerName(name.to_owned())),
            end,
        ));
    };

    let Some(selector_char) = rest.chars().next() else {
        return Err(CommandParseError::new("expected selector variable", start));
    };
    let kind = match selector_char {
        'p' => EntitySelectorKind::NearestPlayer,
        'a' => EntitySelectorKind::AllPlayers,
        'r' => EntitySelectorKind::RandomPlayer,
        'e' => EntitySelectorKind::AllEntities,
        's' => EntitySelectorKind::SelfEntity,
        other => {
            return Err(CommandParseError::new(
                format!("unknown selector '@{other}'"),
                start,
            ));
        }
    };

    let after_var = start + 1 + selector_char.len_utf8();
    let remaining = &input[after_var..];
    if !remaining.starts_with('[') {
        if let Some(next_ch) = remaining.chars().next()
            && !next_ch.is_ascii_whitespace()
        {
            return Err(CommandParseError::new(
                format!("unexpected character '{next_ch}' after selector"),
                after_var,
            ));
        }
        return Ok((EntitySelector::new(kind), after_var));
    }

    let Some(close_rel) = remaining.find(']') else {
        return Err(CommandParseError::new(
            "unterminated selector arguments",
            after_var,
        ));
    };
    let inner = &remaining[1..close_rel];
    let mut filters = BTreeMap::new();
    if !inner.trim().is_empty() {
        for pair in inner.split(',') {
            let trimmed = pair.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Some((k, v)) = trimmed.split_once('=') else {
                return Err(CommandParseError::new(
                    format!("expected key=value in selector filter '{trimmed}'"),
                    after_var,
                ));
            };
            let key = k.trim();
            let val = v.trim();
            if key.is_empty() || val.is_empty() {
                return Err(CommandParseError::new(
                    format!("empty key or value in selector filter '{trimmed}'"),
                    after_var,
                ));
            }
            filters.insert(key.to_owned(), val.to_owned());
        }
    }

    let end = after_var + close_rel + 1;
    Ok((EntitySelector { kind, filters }, end))
}

fn parse_finite_f64(token: &str, cursor: usize) -> Result<f64, CommandParseError> {
    let val = token
        .parse::<f64>()
        .map_err(|_| CommandParseError::new(format!("invalid number '{token}'"), cursor))?;
    if !val.is_finite() {
        return Err(CommandParseError::new(
            format!("number '{token}' must be finite"),
            cursor,
        ));
    }
    Ok(val)
}

fn parse_time_ticks(token: &str, cursor: usize) -> Result<u64, CommandParseError> {
    let (num_str, multiplier) = if let Some(s) = token.strip_suffix('t') {
        (s, 1.0_f64)
    } else if let Some(s) = token.strip_suffix('s') {
        (s, 20.0_f64)
    } else if let Some(s) = token.strip_suffix('d') {
        (s, 24_000.0_f64)
    } else {
        (token, 1.0_f64)
    };
    let value = parse_finite_f64(num_str, cursor)?;
    if value < 0.0 {
        return Err(CommandParseError::new(
            format!("time cannot be negative: '{token}'"),
            cursor,
        ));
    }
    let ticks = (value * multiplier).round();
    if !ticks.is_finite() || ticks > u64::MAX as f64 {
        return Err(CommandParseError::new(
            format!("time value out of range: '{token}'"),
            cursor,
        ));
    }
    Ok(ticks as u64)
}

fn parse_color(token: &str, cursor: usize) -> Result<TextColor, CommandParseError> {
    if let Some(named) = NamedColor::from_name(token) {
        return Ok(TextColor::Named(named));
    }
    if token.starts_with('#')
        && let Some(rgb) = TextColor::from_hex(token)
    {
        return Ok(rgb);
    }
    Err(CommandParseError::new(
        format!("invalid color '{token}'"),
        cursor,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn error_display_and_sdk_conversion() {
        let err = CommandParseError::new("bad token", 4);
        assert_eq!(err.to_string(), "bad token at position 4");
        let sdk: SdkError = err.into();
        assert_eq!(sdk, SdkError::ParseError("bad token at position 4".into()));
    }

    #[test]
    fn coord_axis_and_block_position_resolve() -> TestResult {
        let (arg, end) = parse_arg(&ArgumentType::BlockPosition, "10 ~-5.5 ^2.0 rest", 0)?;
        assert_eq!(end, 13);
        let ParsedArg::BlockPosition(pos) = arg else {
            return Err("expected BlockPosition".into());
        };
        assert_eq!(pos.x, CoordAxis::Absolute(10.0));
        assert_eq!(pos.y, CoordAxis::Relative(-5.5));
        assert_eq!(pos.z, CoordAxis::Local(2.0));

        let resolved = pos.resolve(Vec3::new(100.0, 64.0, -10.0));
        assert_eq!(resolved, BlockPos::new(10, 58, -8));

        let (arg2, _) = parse_arg(&ArgumentType::BlockPosition, "~ ~ ~", 0)?;
        let ParsedArg::BlockPosition(pos2) = arg2 else {
            return Err("expected BlockPosition".into());
        };
        assert_eq!(
            pos2.resolve(Vec3::new(1.9, 2.1, -0.5)),
            BlockPos::new(1, 2, -1)
        );
        Ok(())
    }

    #[test]
    fn entity_selector_parsing() -> TestResult {
        let (arg, end) = parse_arg(
            &ArgumentType::EntitySelector,
            "@e[type=zombie,limit=5] extra",
            0,
        )?;
        assert_eq!(end, 23);
        let ParsedArg::EntitySelector(sel) = arg else {
            return Err("expected EntitySelector".into());
        };
        assert_eq!(sel.kind, EntitySelectorKind::AllEntities);
        assert_eq!(sel.filters.get("type").map(String::as_str), Some("zombie"));
        assert_eq!(sel.filters.get("limit").map(String::as_str), Some("5"));

        for (raw, expected) in [
            ("@p", EntitySelectorKind::NearestPlayer),
            ("@a", EntitySelectorKind::AllPlayers),
            ("@r", EntitySelectorKind::RandomPlayer),
            ("@s", EntitySelectorKind::SelfEntity),
            ("Steve", EntitySelectorKind::PlayerName("Steve".into())),
        ] {
            let (parsed, _) = parse_arg(&ArgumentType::EntitySelector, raw, 0)?;
            let ParsedArg::EntitySelector(s) = parsed else {
                return Err("expected EntitySelector".into());
            };
            assert_eq!(s.kind, expected);
            assert!(s.filters.is_empty());
        }

        assert!(parse_arg(&ArgumentType::EntitySelector, "@x", 0).is_err());
        assert!(parse_arg(&ArgumentType::EntitySelector, "@e[type=zombie", 0).is_err());
        assert!(parse_arg(&ArgumentType::EntitySelector, "@e[badfilter]", 0).is_err());
        Ok(())
    }

    #[test]
    fn primitives_strings_and_bounds() -> TestResult {
        let (b, _) = parse_arg(&ArgumentType::Bool, "true", 0)?;
        assert_eq!(b, ParsedArg::Bool(true));
        assert!(parse_arg(&ArgumentType::Bool, "yes", 0).is_err());

        let (i, _) = parse_arg(&ArgumentType::Integer { min: 0, max: 10 }, "7", 0)?;
        assert_eq!(i, ParsedArg::Integer(7));
        assert!(parse_arg(&ArgumentType::Integer { min: 0, max: 10 }, "11", 0).is_err());

        let (f, _) = parse_arg(
            &ArgumentType::Float {
                min: -1.0,
                max: 1.0,
            },
            "0.5",
            0,
        )?;
        assert_eq!(f, ParsedArg::Float(0.5));
        assert!(parse_arg(&ArgumentType::Float { min: 0.0, max: 1.0 }, "NaN", 0).is_err());

        let (d, _) = parse_arg(
            &ArgumentType::Double {
                min: -10.0,
                max: 10.0,
            },
            "-3.25",
            0,
        )?;
        assert_eq!(d, ParsedArg::Double(-3.25));

        let (w, end) = parse_arg(&ArgumentType::Word, "  hello world", 0)?;
        assert_eq!(w, ParsedArg::Word("hello".into()));
        assert_eq!(end, 7);

        let (q, end) = parse_arg(
            &ArgumentType::QuotedString,
            "\"hello \\\"world\\\"\" next",
            0,
        )?;
        assert_eq!(q, ParsedArg::QuotedString("hello \"world\"".into()));
        assert_eq!(end, 17);
        assert!(parse_arg(&ArgumentType::QuotedString, "\"unterminated", 0).is_err());

        let (g, end) = parse_arg(&ArgumentType::GreedyString, "hello world 123", 6)?;
        assert_eq!(g, ParsedArg::GreedyString("world 123".into()));
        assert_eq!(end, 15);
        Ok(())
    }

    #[test]
    fn domain_argument_types() -> TestResult {
        let (t1, _) = parse_arg(&ArgumentType::TimeTicks, "10t", 0)?;
        assert_eq!(t1, ParsedArg::TimeTicks(10));
        let (t2, _) = parse_arg(&ArgumentType::TimeTicks, "5s", 0)?;
        assert_eq!(t2, ParsedArg::TimeTicks(100));
        let (t3, _) = parse_arg(&ArgumentType::TimeTicks, "2d", 0)?;
        assert_eq!(t3, ParsedArg::TimeTicks(48_000));
        assert!(parse_arg(&ArgumentType::TimeTicks, "-5s", 0).is_err());

        let (c1, _) = parse_arg(&ArgumentType::Color, "dark_red", 0)?;
        assert_eq!(c1, ParsedArg::Color(TextColor::Named(NamedColor::DarkRed)));
        let (c2, _) = parse_arg(&ArgumentType::Color, "#ff8800", 0)?;
        assert_eq!(c2, ParsedArg::Color(TextColor::Rgb(0xff, 0x88, 0x00)));
        assert!(parse_arg(&ArgumentType::Color, "not_a_color", 0).is_err());

        let (a1, _) = parse_arg(&ArgumentType::Angle, "~90", 0)?;
        assert_eq!(a1, ParsedArg::Angle(CoordAxis::Relative(90.0)));
        let (a2, _) = parse_arg(&ArgumentType::Angle, "45.5", 0)?;
        assert_eq!(a2, ParsedArg::Angle(CoordAxis::Absolute(45.5)));
        assert!(parse_arg(&ArgumentType::Angle, "^10", 0).is_err());

        let (gm, _) = parse_arg(&ArgumentType::GameMode, "creative", 0)?;
        assert_eq!(gm, ParsedArg::GameMode(GameMode::Creative));

        let (key, _) = parse_arg(&ArgumentType::NamespacedKey, "minecraft:diamond_sword", 0)?;
        assert_eq!(
            key,
            ParsedArg::NamespacedKey(NamespacedKey::minecraft("diamond_sword")?)
        );
        Ok(())
    }

    #[test]
    fn parsed_args_typed_getters() -> TestResult {
        let mut args = ParsedArgs::new();
        args.insert("flag", ParsedArg::Bool(true));
        args.insert("count", ParsedArg::Integer(42));
        args.insert("ratio", ParsedArg::Double(0.75));
        args.insert("msg", ParsedArg::QuotedString("hi".into()));
        args.insert(
            "target",
            ParsedArg::EntitySelector(EntitySelector::new(EntitySelectorKind::SelfEntity)),
        );
        args.insert(
            "pos",
            ParsedArg::BlockPosition(BlockPositionArg::new(
                CoordAxis::Absolute(1.0),
                CoordAxis::Absolute(2.0),
                CoordAxis::Absolute(3.0),
            )),
        );
        args.insert("gm", ParsedArg::GameMode(GameMode::Spectator));
        args.insert(
            "item",
            ParsedArg::NamespacedKey(NamespacedKey::minecraft("stone")?),
        );
        args.insert("delay", ParsedArg::TimeTicks(60));
        args.insert(
            "color",
            ParsedArg::Color(TextColor::Named(NamedColor::Gold)),
        );

        assert_eq!(args.get_bool("flag"), Some(true));
        assert_eq!(args.get_i32("count"), Some(42));
        assert_eq!(args.get_f64("ratio"), Some(0.75));
        assert_eq!(args.get_str("msg"), Some("hi"));
        assert_eq!(
            args.get_selector("target").map(|s| &s.kind),
            Some(&EntitySelectorKind::SelfEntity)
        );
        assert!(args.get_block_pos("pos").is_some());
        assert_eq!(args.get_game_mode("gm"), Some(GameMode::Spectator));
        assert_eq!(args.get_key("item").map(NamespacedKey::key), Some("stone"));
        assert_eq!(args.get_time_ticks("delay"), Some(60));
        assert_eq!(
            args.get_color("color"),
            Some(TextColor::Named(NamedColor::Gold))
        );
        assert_eq!(args.get_i32("flag"), None);
        Ok(())
    }

    #[test]
    fn resolve_from_location_local_basis_and_mixed_rejection() -> SdkResult<()> {
        let world = crate::identity::WorldId::new("world")?;
        let eps = 1e-6;

        let facing_south = Location::new(world.clone(), 10.0, 64.0, 20.0, 0.0, 0.0);
        let forward_south = BlockPositionArg::new(
            CoordAxis::Local(0.0),
            CoordAxis::Local(0.0),
            CoordAxis::Local(5.0),
        )
        .resolve_from_location(&facing_south)?;
        assert!((forward_south.x - 10.0).abs() < eps);
        assert!((forward_south.y - 64.0).abs() < eps);
        assert!((forward_south.z - 25.0).abs() < eps);

        let left_south = BlockPositionArg::new(
            CoordAxis::Local(3.0),
            CoordAxis::Local(0.0),
            CoordAxis::Local(0.0),
        )
        .resolve_from_location(&facing_south)?;
        assert!((left_south.x - 13.0).abs() < eps);
        assert!((left_south.y - 64.0).abs() < eps);
        assert!((left_south.z - 20.0).abs() < eps);

        let facing_west = Location::new(world, 10.0, 64.0, 20.0, 90.0, 0.0);
        let forward_west = BlockPositionArg::new(
            CoordAxis::Local(0.0),
            CoordAxis::Local(0.0),
            CoordAxis::Local(5.0),
        )
        .resolve_from_location(&facing_west)?;
        assert!((forward_west.x - 5.0).abs() < eps);
        assert!((forward_west.y - 64.0).abs() < eps);
        assert!((forward_west.z - 20.0).abs() < eps);

        let mixed = BlockPositionArg::new(
            CoordAxis::Local(1.0),
            CoordAxis::Relative(0.0),
            CoordAxis::Absolute(2.0),
        )
        .resolve_from_location(&facing_south);
        assert!(matches!(mixed, Err(SdkError::ParseError(_))));

        Ok(())
    }
}
