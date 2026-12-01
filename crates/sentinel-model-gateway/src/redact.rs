//! Secret scrubbing for text that is about to leave the host or reach an agent.

pub const REDACTED: &str = "[REDACTED]";

/// Prefixes of common API key formats. A match must continue with at least
/// [`MIN_KEY_TAIL`] key characters to count.
const KEY_PREFIXES: &[&str] = &[
    "sk-ant-",
    "sk-proj-",
    "sk-",
    "ghp_",
    "github_pat_",
    "xoxb-",
    "AKIA",
    "AIza",
];
const MIN_KEY_TAIL: usize = 16;

/// Replaces every known secret and anything shaped like an API key or private
/// key block. Returns the scrubbed text and how many replacements were made.
pub fn redact(text: &str, known: &[String]) -> (String, u32) {
    let mut out = text.to_owned();
    let mut count = 0u32;
    for secret in known {
        // Very short "secrets" would scrub ordinary words; the store never
        // holds keys this short.
        if secret.len() >= 8 && out.contains(secret.as_str()) {
            count += out.matches(secret.as_str()).count() as u32;
            out = out.replace(secret.as_str(), REDACTED);
        }
    }
    let (o, n) = redact_pem(&out);
    out = o;
    count += n;
    let (o, n) = redact_key_shapes(&out);
    (o, count + n)
}

fn redact_pem(text: &str) -> (String, u32) {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut count = 0;
    while let Some(start) = rest.find("-----BEGIN ") {
        let after = &rest[start..];
        let Some(end_marker) = after.find("-----END ") else {
            break;
        };
        let tail = &after[end_marker + 9..];
        let Some(close) = tail.find("-----") else {
            break;
        };
        let block_len = end_marker + 9 + close + 5;
        out.push_str(&rest[..start]);
        out.push_str(REDACTED);
        rest = &after[block_len..];
        count += 1;
    }
    out.push_str(rest);
    (out, count)
}

fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

fn redact_key_shapes(text: &str) -> (String, u32) {
    let mut out = String::with_capacity(text.len());
    let mut count = 0;
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < text.len() {
        let boundary = i == 0 || !is_key_char(text[..i].chars().next_back().unwrap_or(' '));
        let mut matched = None;
        if boundary {
            for prefix in KEY_PREFIXES {
                if text[i..].starts_with(prefix) {
                    let tail = text[i + prefix.len()..]
                        .chars()
                        .take_while(|c| is_key_char(*c))
                        .count();
                    if tail >= MIN_KEY_TAIL {
                        matched = Some(prefix.len() + tail);
                        break;
                    }
                }
            }
        }
        if let Some(len) = matched {
            out.push_str(REDACTED);
            count += 1;
            i += len;
        } else {
            let ch_len = utf8_len(bytes[i]);
            out.push_str(&text[i..i + ch_len]);
            i += ch_len;
        }
    }
    (out, count)
}

fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    }
}
