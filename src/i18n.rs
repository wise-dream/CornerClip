//! UI language, taken from the system locale. Anything not translated falls back to English.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Ru,
}

pub struct Strings {
    pub search_hint: &'static str,
    pub empty: &'static str,
    pub not_found: &'static str,
    pub already_running: &'static str,
    pub not_running: &'static str,
}

const EN: Strings = Strings {
    search_hint: "Search  ( / or Ctrl+F )",
    empty: "Clipboard is empty",
    not_found: "Nothing found",
    already_running: "cornerclip is already running",
    not_running: "the cornerclip daemon is not running (systemctl --user start cornerclip)",
};

const RU: Strings = Strings {
    search_hint: "Поиск  ( / или Ctrl+F )",
    empty: "Буфер пуст",
    not_found: "Ничего не найдено",
    already_running: "cornerclip уже запущен",
    not_running: "демон cornerclip не запущен (systemctl --user start cornerclip)",
};

impl Lang {
    /// The first non-empty value of LANGUAGE, LC_ALL, LC_MESSAGES, LANG decides (gettext order).
    pub fn from_vars(vars: [&str; 4]) -> Lang {
        let value = vars.into_iter().find(|v| !v.is_empty()).unwrap_or_default();
        // "ru_RU.UTF-8", "ru:en" -> "ru"
        let code = value.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or_default();
        match code {
            "ru" => Lang::Ru,
            _ => Lang::En,
        }
    }

    pub fn from_env() -> Lang {
        let var = |name| std::env::var(name).unwrap_or_default();
        let vars = [var("LANGUAGE"), var("LC_ALL"), var("LC_MESSAGES"), var("LANG")];
        Lang::from_vars([&vars[0], &vars[1], &vars[2], &vars[3]])
    }

    pub fn strings(self) -> &'static Strings {
        match self {
            Lang::En => &EN,
            Lang::Ru => &RU,
        }
    }
}

/// Strings for the current system language.
pub fn current() -> &'static Strings {
    Lang::from_env().strings()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lang(language: &str, lc_all: &str, lc_messages: &str, lang: &str) -> Lang {
        Lang::from_vars([language, lc_all, lc_messages, lang])
    }

    #[test]
    fn russian_locales_are_detected() {
        assert_eq!(lang("", "", "", "ru_RU.UTF-8"), Lang::Ru);
        assert_eq!(lang("", "", "", "ru"), Lang::Ru);
        assert_eq!(lang("ru:en", "", "", "en_US.UTF-8"), Lang::Ru);
    }

    #[test]
    fn everything_else_is_english() {
        assert_eq!(lang("", "", "", "en_US.UTF-8"), Lang::En);
        assert_eq!(lang("", "", "", "de_DE.UTF-8"), Lang::En);
        assert_eq!(lang("", "", "", "C"), Lang::En);
        assert_eq!(lang("", "", "", ""), Lang::En);
        assert_eq!(lang("", "", "", "rust"), Lang::En);
    }

    #[test]
    fn precedence_follows_gettext() {
        assert_eq!(lang("", "ru_RU.UTF-8", "en_US", "en_US"), Lang::Ru);
        assert_eq!(lang("", "en_US", "ru_RU", "ru_RU"), Lang::En);
        assert_eq!(lang("", "", "ru_RU", "en_US"), Lang::Ru);
    }

    #[test]
    fn every_language_has_all_strings() {
        for l in [Lang::En, Lang::Ru] {
            let s = l.strings();
            for text in [s.search_hint, s.empty, s.not_found, s.already_running, s.not_running] {
                assert!(!text.is_empty());
            }
        }
    }
}
