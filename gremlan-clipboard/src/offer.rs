//! What a clipboard offer on Linux means: the formats (mime types) the copying program lists.
//! Kept apart from the portal so it can be tested anywhere.

/// Text formats, best first. `UTF8_STRING` is what X11 programs (through Xwayland) offer.
pub const TEXT_FORMATS: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

/// The format a password manager adds to mark a copy as secret (KDE's convention, set by
/// KeePassXC among others). Its value is `secret`.
pub const SECRET_FORMAT: &str = "x-kde-passwordManagerHint";

/// The best text format on offer, if any.
pub fn text_format(offered: &[String]) -> Option<&'static str> {
    TEXT_FORMATS.into_iter().find(|format| {
        offered
            .iter()
            .any(|offer| offer.eq_ignore_ascii_case(format))
    })
}

/// Whether the copy is marked secret. Fails closed: the mark's presence is enough, whatever its
/// value, so a copy is never read just to find out.
pub fn is_secret(offered: &[String]) -> bool {
    offered
        .iter()
        .any(|offer| offer.eq_ignore_ascii_case(SECRET_FORMAT))
}
