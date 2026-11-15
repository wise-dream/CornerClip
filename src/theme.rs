//! Colors: a built-in dark palette; `[colors]` in the config overrides any of them.

use crate::config::ColorOverrides;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

pub fn parse_hex(s: &str) -> Option<Rgba> {
    let h = s.strip_prefix('#')?;
    if !(h.len() == 6 || h.len() == 8) || !h.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| v as f32 / 255.0);
    Some(Rgba {
        r: byte(0)?,
        g: byte(2)?,
        b: byte(4)?,
        a: if h.len() == 8 { byte(6)? } else { 1.0 },
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub background: Rgba,
    pub surface: Rgba,
    pub hover: Rgba,
    pub text: Rgba,
    pub dim_text: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub divider: Rgba,
}

impl Palette {
    pub fn default_dark() -> Palette {
        let c = |s: &str| parse_hex(s).expect("valid builtin color");
        Palette {
            background: c("#1B1B1B"),
            surface: c("#2E2E2E"),
            hover: c("#434343"),
            text: c("#E7E7E7"),
            dim_text: c("#A0A0A0"),
            accent: c("#63D0DF"),
            on_accent: c("#000000"),
            divider: c("#444444"),
        }
    }

    pub fn resolve(o: &ColorOverrides) -> Palette {
        let mut p = Palette::default_dark();
        let set = |slot: &mut Rgba, v: &Option<String>| {
            if let Some(c) = v.as_deref().and_then(parse_hex) {
                *slot = c;
            }
        };
        set(&mut p.background, &o.background);
        set(&mut p.surface, &o.surface);
        set(&mut p.hover, &o.hover);
        set(&mut p.text, &o.text);
        set(&mut p.dim_text, &o.dim_text);
        set(&mut p.accent, &o.accent);
        set(&mut p.divider, &o.divider);
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(s: &str) -> Rgba {
        parse_hex(s).unwrap()
    }

    #[test]
    fn parses_hex_with_and_without_alpha() {
        let c = parse_hex("#63D0DFFF").unwrap();
        assert!((c.r - 0x63 as f32 / 255.0).abs() < 1e-6);
        assert!((c.a - 1.0).abs() < 1e-6);
        let d = parse_hex("#1b1b1b").unwrap();
        assert_eq!(d.a, 1.0);
        assert!((parse_hex("#00000080").unwrap().a - 128.0 / 255.0).abs() < 1e-6);
        assert!(parse_hex("nope").is_none());
        assert!(parse_hex("#12345").is_none());
    }

    #[test]
    fn no_overrides_gives_the_default_palette() {
        let p = Palette::resolve(&ColorOverrides::default());
        assert_eq!(p, Palette::default_dark());
        assert_eq!(p.background, rgb("#1B1B1B"));
        assert_eq!(p.accent, rgb("#63D0DF"));
    }

    #[test]
    fn overrides_win() {
        let o = ColorOverrides { accent: Some("#FF0000".into()), ..Default::default() };
        let p = Palette::resolve(&o);
        assert_eq!(p.accent, rgb("#FF0000"));
        assert_eq!(p.background, rgb("#1B1B1B"));
    }

    #[test]
    fn divider_override_wins() {
        let o = ColorOverrides { divider: Some("#222222".into()), ..Default::default() };
        assert_eq!(Palette::resolve(&o).divider, rgb("#222222"));
    }

    #[test]
    fn invalid_override_is_ignored() {
        let o = ColorOverrides { accent: Some("red".into()), ..Default::default() };
        assert_eq!(Palette::resolve(&o).accent, rgb("#63D0DF"));
    }
}
