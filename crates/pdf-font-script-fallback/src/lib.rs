//! Noto faces that cover the scripts the Standard 14 substitutes lack: CJK and Hebrew.
//!
//! The faces are licensed under the SIL Open Font License 1.1; see the `assets` directory.

/// Noto Sans CJK JP Regular, an OpenType font file. It also covers Greek, Cyrillic, and symbols,
/// such as card suits, that the Western Latin substitutes lack.
pub const NOTO_SANS_CJK: &[u8] = include_bytes!("../assets/NotoSansCJKjp-Regular.otf");

/// Noto Sans Hebrew Regular, an OpenType font file.
pub const NOTO_SANS_HEBREW: &[u8] = include_bytes!("../assets/NotoSansHebrew-Regular.otf");
