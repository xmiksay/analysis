//! Space slugs: one DNS label of the space's host (`{slug}.{base host}`).

pub const MIN_LEN: usize = 3;
pub const MAX_LEN: usize = 40;

/// Labels that name infrastructure, never a space.
pub const RESERVED: &[&str] = &[
    "www", "api", "admin", "mail", "smtp", "app", "auth", "login", "static", "assets",
];

/// `Err(reason)`: `too_short`, `too_long`, `invalid_chars` (only `[a-z0-9-]`),
/// `edge_hyphen` (starts or ends with `-`), `reserved`.
pub fn validate(slug: &str) -> Result<(), &'static str> {
    shape(slug, MIN_LEN, MAX_LEN)?;
    if RESERVED.contains(&slug) {
        return Err("reserved");
    }
    Ok(())
}

/// The label rules without the reserved list, `min..=max` bytes: also the slugs
/// of topics, analyses and overview pages.
pub fn shape(slug: &str, min: usize, max: usize) -> Result<(), &'static str> {
    if slug.len() < min {
        return Err("too_short");
    }
    if slug.len() > max {
        return Err("too_long");
    }
    if !slug
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("invalid_chars");
    }
    if slug.starts_with('-') || slug.ends_with('-') {
        return Err("edge_hyphen");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_dns_labels() {
        for ok in ["abc", "acme-corp", "a1b", "x".repeat(40).as_str(), "123"] {
            assert_eq!(validate(ok), Ok(()), "{ok}");
        }
    }

    #[test]
    fn rejects_with_a_reason() {
        let long = "x".repeat(41);
        for (bad, reason) in [
            ("ab", "too_short"),
            ("", "too_short"),
            (long.as_str(), "too_long"),
            ("Acme", "invalid_chars"),
            ("ac_me", "invalid_chars"),
            ("a.b.c", "invalid_chars"),
            ("čau", "invalid_chars"),
            ("-acme", "edge_hyphen"),
            ("acme-", "edge_hyphen"),
            ("www", "reserved"),
            ("api", "reserved"),
            ("admin", "reserved"),
            ("mail", "reserved"),
        ] {
            assert_eq!(validate(bad), Err(reason), "{bad}");
        }
    }
}
