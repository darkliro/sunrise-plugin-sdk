pub const SECTION_SIGN: char = '§';

fn is_legacy_color_code(c: char) -> bool {
    matches!(
        c,
        '0'..='9' | 'a'..='f' | 'A'..='F' | 'k'..='o' | 'K'..='O' | 'r' | 'R'
    )
}

fn is_legacy_or_hex_marker(c: char) -> bool {
    is_legacy_color_code(c) || matches!(c, 'x' | 'X')
}

fn parse_hex6(s: &str) -> Option<[u8; 6]> {
    let bytes = s.as_bytes();
    if bytes.len() < 6 {
        return None;
    }
    let hex = [bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]];
    if hex.iter().all(u8::is_ascii_hexdigit) {
        Some(hex)
    } else {
        None
    }
}

fn strip_bungee_hex_rest(prefix: char, after_prefix: &str) -> Option<&str> {
    let mut rest = after_prefix.strip_prefix(['x', 'X'])?;
    for _ in 0..6 {
        rest = rest.strip_prefix(prefix)?;
        let first = *rest.as_bytes().first()?;
        if !first.is_ascii_hexdigit() {
            return None;
        }
        rest = &rest[1..];
    }
    Some(rest)
}

pub fn translate_alternate_color_codes(alt_color_char: char, input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(ch) = rest.chars().next() {
        let after_ch = &rest[ch.len_utf8()..];
        if ch == alt_color_char {
            if let Some(after_hash) = after_ch.strip_prefix('#')
                && let Some(hex) = parse_hex6(after_hash)
            {
                out.push(SECTION_SIGN);
                out.push('x');
                for b in hex {
                    out.push(SECTION_SIGN);
                    out.push(b.to_ascii_lowercase() as char);
                }
                rest = &after_hash[6..];
                continue;
            }
            if let Some(code) = after_ch.chars().next()
                && is_legacy_or_hex_marker(code)
            {
                out.push(SECTION_SIGN);
                out.push(code.to_ascii_lowercase());
                rest = &after_ch[code.len_utf8()..];
                continue;
            }
        }
        out.push(ch);
        rest = after_ch;
    }

    out
}

pub fn strip_color_codes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(ch) = rest.chars().next() {
        let after_ch = &rest[ch.len_utf8()..];
        if ch == SECTION_SIGN || ch == '&' {
            if let Some(after_hash) = after_ch.strip_prefix('#')
                && parse_hex6(after_hash).is_some()
            {
                rest = &after_hash[6..];
                continue;
            }
            if let Some(after_bungee) = strip_bungee_hex_rest(ch, after_ch) {
                rest = after_bungee;
                continue;
            }
            if let Some(code) = after_ch.chars().next()
                && is_legacy_color_code(code)
            {
                rest = &after_ch[code.len_utf8()..];
                continue;
            }
        }
        out.push(ch);
        rest = after_ch;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translate_legacy_codes() {
        assert_eq!(
            translate_alternate_color_codes('&', "&aHello &lWorld&r!"),
            "§aHello §lWorld§r!"
        );
        assert_eq!(
            translate_alternate_color_codes('&', "&A&B&C&D&E&F&K&L&M&N&O&R&X"),
            "§a§b§c§d§e§f§k§l§m§n§o§r§x"
        );
        assert_eq!(
            translate_alternate_color_codes('&', "&0&1&2&3&4&5&6&7&8&9"),
            "§0§1§2§3§4§5§6§7§8§9"
        );
        assert_eq!(
            translate_alternate_color_codes('!', "!aCustom !#FF00aaAlt"),
            "§aCustom §x§f§f§0§0§a§aAlt"
        );
    }

    #[test]
    fn translate_hex_codes() {
        assert_eq!(
            translate_alternate_color_codes('&', "&#FF00AaHello"),
            "§x§f§f§0§0§a§aHello"
        );
        assert_eq!(
            translate_alternate_color_codes('&', "&#123456&#abcdef"),
            "§x§1§2§3§4§5§6§x§a§b§c§d§e§f"
        );
        assert_eq!(
            translate_alternate_color_codes('&', "&x&F&F&0&0&A&AHello"),
            "§x§f§f§0§0§a§aHello"
        );
    }

    #[test]
    fn translate_invalid_and_edge_sequences() {
        assert_eq!(translate_alternate_color_codes('&', ""), "");
        assert_eq!(translate_alternate_color_codes('&', "&"), "&");
        assert_eq!(translate_alternate_color_codes('&', "&z"), "&z");
        assert_eq!(translate_alternate_color_codes('&', "&#"), "&#");
        assert_eq!(translate_alternate_color_codes('&', "&#123"), "&#123");
        assert_eq!(translate_alternate_color_codes('&', "&#12345g"), "&#12345g");
        assert_eq!(
            translate_alternate_color_codes('&', "Fish & Chips &aOK&"),
            "Fish & Chips §aOK&"
        );
        assert_eq!(
            translate_alternate_color_codes('&', "&&#FF00AA"),
            "&§x§f§f§0§0§a§a"
        );
        assert_eq!(
            translate_alternate_color_codes('&', "&#123&aOK"),
            "&#123§aOK"
        );
    }

    #[test]
    fn translate_utf8_and_minimessage_passthrough() {
        assert_eq!(
            translate_alternate_color_codes('&', "&aCafé 日本語 🚀 &é &#ff0000é"),
            "§aCafé 日本語 🚀 &é §x§f§f§0§0§0§0é"
        );
        assert_eq!(
            translate_alternate_color_codes(
                '&',
                "<gradient:#ff0000:#00ff00>Hello &lWorld</gradient>"
            ),
            "<gradient:#ff0000:#00ff00>Hello §lWorld</gradient>"
        );
    }

    #[test]
    fn strip_legacy_and_hex_codes() {
        assert_eq!(strip_color_codes("§aHello §lWorld§r!"), "Hello World!");
        assert_eq!(strip_color_codes("&aHello &LWorld&R!"), "Hello World!");
        assert_eq!(
            strip_color_codes("&#FF00AAHello §#00ff00World"),
            "Hello World"
        );
        assert_eq!(
            strip_color_codes("§x§f§f§0§0§a§aHello &X&0&0&F&F&0&0World"),
            "Hello World"
        );
    }

    #[test]
    fn strip_invalid_utf8_and_minimessage_passthrough() {
        assert_eq!(strip_color_codes(""), "");
        assert_eq!(strip_color_codes("&"), "&");
        assert_eq!(strip_color_codes("§"), "§");
        assert_eq!(
            strip_color_codes("&z §z &#123 §#12345g"),
            "&z §z &#123 §#12345g"
        );
        assert_eq!(strip_color_codes("&xhello §x§1§2§3"), "&xhello §x");
        assert_eq!(strip_color_codes("&x&1&2&z"), "&x&z");
        assert_eq!(strip_color_codes("Fish & Chips"), "Fish & Chips");
        assert_eq!(
            strip_color_codes("§aCafé 日本語 🚀 &é &#112233é"),
            "Café 日本語 🚀 &é é"
        );
        assert_eq!(
            strip_color_codes("<red><bold>Hello</bold> &aWorld</red>"),
            "<red><bold>Hello</bold> World</red>"
        );
    }

    #[test]
    fn roundtrip_translate_then_strip() {
        let raw = "&aWelcome &#ff8800Player &x&1&2&3&4&5&6&l! <green>Mini</green>";
        let translated = translate_alternate_color_codes('&', raw);
        assert_eq!(
            strip_color_codes(&translated),
            "Welcome Player ! <green>Mini</green>"
        );
        assert_eq!(
            strip_color_codes(raw),
            "Welcome Player ! <green>Mini</green>"
        );
    }
}
