//! What a decoded payload is: the finding's label.

/// The label for a payload: `link`, `email`, `phone`, `wifi`, `contact_card`
/// or `text`.
pub(crate) fn label(text: &str) -> &'static str {
    let text = text.trim_start();
    let starts = |prefix: &str| {
        text.len() >= prefix.len() && text.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    };
    if ["mailto:", "matmsg:", "smtp:"].iter().any(|p| starts(p)) {
        return "email";
    }
    if ["tel:", "sms:", "smsto:", "mms:", "mmsto:"].iter().any(|p| starts(p)) {
        return "phone";
    }
    if starts("wifi:") {
        return "wifi";
    }
    if ["begin:vcard", "mecard:", "bizcard:"].iter().any(|p| starts(p)) {
        return "contact_card";
    }
    let token = text.trim_end();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return "text";
    }
    if has_scheme(token) || is_bare_link(token) {
        return "link";
    }
    if is_bare_email(token) {
        return "email";
    }
    "text"
}

/// `scheme://…` for any scheme, or one of the schemes that are written
/// without the slashes.
fn has_scheme(token: &str) -> bool {
    const OPAQUE: [&str; 12] = [
        "bitcoin", "ethereum", "litecoin", "tron", "ton", "upi", "geo", "magnet", "market", "tg", "whatsapp", "skype",
    ];
    let Some((scheme, rest)) = token.split_once(':') else {
        return false;
    };
    let valid = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid && !rest.is_empty() && (rest.starts_with("//") || OPAQUE.iter().any(|s| scheme.eq_ignore_ascii_case(s)))
}

/// A link written without a scheme: `www.example.com` or `t.me/+abc`. A bare
/// `name.ext` with no path is left as text, since it is as likely a file name.
fn is_bare_link(token: &str) -> bool {
    let (host, path) = match token.find(['/', '?', '#']) {
        Some(at) => (&token[..at], true),
        None => (token, false),
    };
    let www = host.len() > 4 && host.as_bytes()[..4].eq_ignore_ascii_case(b"www.");
    (path || www) && is_domain(host)
}

fn is_domain(host: &str) -> bool {
    let host = host.rsplit_once(':').map_or(host, |(name, port)| {
        if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
            name
        } else {
            host
        }
    });
    let mut labels = 0;
    let mut last = "";
    for label in host.split('.') {
        let fine = !label.is_empty()
            && label.chars().all(|c| c.is_alphanumeric() || c == '-')
            && !label.starts_with('-')
            && !label.ends_with('-');
        if !fine {
            return false;
        }
        labels += 1;
        last = label;
    }
    labels >= 2 && last.chars().count() >= 2 && last.chars().all(char::is_alphabetic)
}

fn is_bare_email(token: &str) -> bool {
    match token.split_once('@') {
        Some((name, host)) => {
            !name.is_empty()
                && !host.contains('@')
                && name.chars().all(|c| c.is_alphanumeric() || "._%+-".contains(c))
                && is_domain(host)
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::label;

    #[test]
    fn labels() {
        for (text, expected) in [
            ("https://example.com/a?b=c", "link"),
            ("HTTP://EXAMPLE.COM", "link"),
            ("tg://resolve?domain=someone", "link"),
            ("bitcoin:bc1qxyz?amount=1", "link"),
            ("upi://pay?pa=a@b", "link"),
            ("www.example.com", "link"),
            ("t.me/+AbCd", "link"),
            ("example.com:8080/x", "link"),
            ("пример.рф/путь", "link"),
            ("mailto:a@example.com", "email"),
            ("MATMSG:TO:a@example.com;SUB:Hi;BODY:Yo;;", "email"),
            ("someone@example.com", "email"),
            ("tel:+15550100", "phone"),
            ("SMSTO:+15550100:hello", "phone"),
            ("sms:+15550100?body=hi", "phone"),
            ("WIFI:T:WPA;S:Net;P:pass;;", "wifi"),
            ("BEGIN:VCARD\nVERSION:3.0\nFN:A\nEND:VCARD", "contact_card"),
            ("MECARD:N:Doe,John;TEL:5550100;;", "contact_card"),
            ("  https://example.com\n", "link"),
            ("hello world", "text"),
            ("Note: call me", "text"),
            ("note:later", "text"),
            ("report.pdf", "text"),
            ("example.com", "text"),
            ("3.14/2", "text"),
            ("a@b", "text"),
            ("see https://example.com now", "text"),
            ("BEGIN:VEVENT\nEND:VEVENT", "text"),
            ("://x", "text"),
            ("", "text"),
            ("@", "text"),
            ("/", "text"),
            (":", "text"),
            ("www.", "text"),
        ] {
            assert_eq!(label(text), expected, "{text:?}");
        }
    }
}
