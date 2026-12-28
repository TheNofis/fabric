//! Words from strangers: cut to size, without markup and control characters.

const TITLE: usize = 200;
const BODY: usize = 1000;
/// Bytes looked at at all.
const INPUT: usize = 16 * 1024;
const TAG: usize = 2048;
/// Other names in angle brackets are the sender's words: "Vec<String>".
const TAGS: [&str; 20] = ["a", "b", "i", "u", "s", "br", "p", "img", "span", "font", "div", "em", "strong", "tt", "code", "big", "small", "sub", "sup", "markup"];

fn head(text: &str) -> &str {
    &text[..text.floor_char_boundary(INPUT)]
}

fn cut(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

/// Control characters and those that turn the direction of the text around them.
fn invisible(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// One line of at most `limit` characters.
pub fn line(text: &str, limit: usize) -> String {
    let words: String = head(text).chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !invisible(*c)).collect();
    cut(words.trim(), limit)
}

pub fn title(text: &str) -> String {
    line(text, TITLE)
}

/// A body without its markup, and the source of its first picture.
pub fn plain(body: &str) -> (String, Option<String>) {
    let mut rest = head(body);
    let (mut text, mut picture) = (String::new(), None);
    while let Some(at) = rest.find(['<', '&']) {
        text.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some((name, attributes, length)) = tag(rest) {
            match name.as_str() {
                "br" | "/p" | "/div" => text.push('\n'),
                "img" => picture = picture.or_else(|| source(attributes)),
                _ => {}
            }
            rest = &rest[length..];
        } else if let Some((c, length)) = entity(rest) {
            text.push(c);
            rest = &rest[length..];
        } else {
            text.push_str(&rest[..1]);
            rest = &rest[1..];
        }
    }
    text.push_str(rest);
    let mut clean = String::with_capacity(text.len());
    for line in text.lines() {
        let line: String = line.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| !invisible(*c)).collect();
        if !line.trim().is_empty() || !clean.ends_with("\n\n") {
            clean.push_str(line.trim_end());
            clean.push('\n');
        }
    }
    (cut(clean.trim(), BODY), picture)
}

/// The opposite of `plain`, for the history file: the Python shell wrote markup there.
pub fn markup(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Name in lower case ("/p" for an end), attributes, length.
fn tag(text: &str) -> Option<(String, &str, usize)> {
    let inside = text.strip_prefix('<')?;
    let mut quote = None;
    let end = inside.bytes().take(TAG).position(|byte| match quote {
        Some(open) => { if byte == open { quote = None } false }
        None => { if matches!(byte, b'"' | b'\'') { quote = Some(byte) } byte == b'>' }
    })?;
    let (inside, length) = (&inside[..end], end + 2);
    let (slash, words) = inside.strip_prefix('/').map_or(("", inside), |rest| ("/", rest));
    let name_end = words.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(words.len());
    let name = words[..name_end].to_ascii_lowercase();
    TAGS.contains(&name.as_str()).then(|| (format!("{slash}{name}"), &words[name_end..], length))
}

fn source(attributes: &str) -> Option<String> {
    let at = attributes.to_ascii_lowercase().find("src=")?;
    let value = &attributes[at + 4..];
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let value = value[1..].split(quote).next()?;
    Some(plain(value).0) // its entities
}

fn entity(text: &str) -> Option<(char, usize)> {
    let end = text.bytes().take(12).position(|byte| byte == b';')?;
    let c = match text.get(1..end)? {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        name => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) { Some(hex) => u32::from_str_radix(hex, 16), None => number.parse() };
            char::from_u32(code.ok()?)?
        }
    };
    Some((c, end + 1))
}

/// A one-time code: 4 to 8 digits, or "123-456", in a message that says it is a code.
pub fn code_in(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    if !["code", "код", "пароль", "password", "pin", "otp", "verif", "подтвержд"].iter().any(|word| lower.contains(word)) {
        return None;
    }
    let bytes = text.as_bytes();
    let digits = |from: usize| bytes[from.min(bytes.len())..].iter().take_while(|byte| byte.is_ascii_digit()).count();
    let mut at = 0;
    while at < bytes.len() {
        let length = digits(at);
        if length > 0 && (at == 0 || bytes[at - 1] != b'+') {
            if (4..=8).contains(&length) {
                return Some(text[at..at + length].to_owned());
            }
            if length == 3 && matches!(bytes.get(at + 3), Some(b' ' | b'-')) && digits(at + 4) == 3 {
                return Some(format!("{}{}", &text[at..at + 3], &text[at + 4..at + 7]));
            }
        }
        at += length.max(1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_becomes_text() {
        let text = |body: &str| plain(body).0;
        assert_eq!(text("<b>Tom</b> &amp; <a href=\"https://a.b/?x=1>2\">Jerry</a><br/>new&#39;s &#x41;"), "Tom & Jerry\nnew's A");
        assert_eq!(text("Tom & Jerry &unknown; a < b, Vec<String> &"), "Tom & Jerry &unknown; a < b, Vec<String> &");
        assert_eq!(text("<b never closed"), "<b never closed");
        assert_eq!(text("&lt;b&gt;literal&lt;/b&gt;"), "<b>literal</b>", "what was escaped is not read again");
        assert_eq!(text("a\r\n\n\n\n\nb\t\u{7}\u{202E}c"), "a\n\nb c");
        assert_eq!(plain("look <IMG alt='x' src='file:///tmp/a%20b.png'/>"), ("look".into(), Some("file:///tmp/a%20b.png".into())));
        for hostile in ["<", "&", "<a", "&#99999999999;", "&#xD800;", "<é", "&é;", "<img src=", "<img src=é>"] {
            plain(hostile);
        }
        for text in ["a <b>x</b> &amp;", "1 < 2 & 3 > 2"] {
            assert_eq!(plain(&markup(text)).0, text, "a restart changes nothing");
        }
    }

    #[test]
    fn sizes() {
        assert_eq!(plain(&"я".repeat(1_000_000)).0.chars().count(), BODY + 1);
        assert_eq!(title(&format!(" two\nlines {}", "x".repeat(5000))).chars().count(), TITLE + 1);
        assert_eq!(title(" two\nlines "), "two lines");
        let start = std::time::Instant::now();
        plain(&"<a &".repeat(1_000_000));
        assert!(start.elapsed().as_secs() < 2);
    }

    #[test]
    fn codes() {
        let code = |text| code_in(text).unwrap_or_default();
        assert_eq!(code("Your Apple Account Code is: 136438. Don't share it with anyone."), "136438");
        assert_eq!(code("7110 - код подтверждения Cloud.ru"), "7110");
        assert_eq!(code("Код 123-456 для входа"), "123456");
        assert_eq!(code("Pay +79220827679, code 4821"), "4821");
        assert_eq!((code("Встречаемся в 1900 у входа"), code("Your code is ready"), code("code 123456789")), Default::default());
    }
}
