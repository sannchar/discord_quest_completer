/// UI language selection, defaulting to English.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Lang {
    En,
    Ru,
}

impl Lang {
    pub(crate) fn load() -> Self {
        #[cfg(windows)]
        {
            use winreg::{RegKey, enums::HKEY_CURRENT_USER};
            let code: String = RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey("Software\\DiscordQuestRunner")
                .and_then(|key| key.get_value("Language"))
                .unwrap_or_default();
            return if code.eq_ignore_ascii_case("ru") {
                Self::Ru
            } else {
                Self::En
            };
        }
        #[cfg(not(windows))]
        Self::En
    }

    pub(crate) fn save(self) -> bool {
        #[cfg(windows)]
        {
            use winreg::{RegKey, enums::HKEY_CURRENT_USER};
            let code = match self {
                Self::En => "en",
                Self::Ru => "ru",
            };
            return RegKey::predef(HKEY_CURRENT_USER)
                .create_subkey("Software\\DiscordQuestRunner")
                .and_then(|(key, _)| key.set_value("Language", &code))
                .is_ok();
        }
        #[cfg(not(windows))]
        false
    }

    pub(crate) fn pick(self, en: &'static str, ru: &'static str) -> &'static str {
        match self {
            Self::En => en,
            Self::Ru => ru,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_expected_language_string() {
        assert_eq!(Lang::En.pick("Quests", "Квесты"), "Quests");
        assert_eq!(Lang::Ru.pick("Quests", "Квесты"), "Квесты");
    }
}
