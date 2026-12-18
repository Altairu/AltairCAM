//! アプリケーションの多言語対応 (日本語 / 英語)

use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

/// 表示言語
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    Ja,
    En,
}

impl Default for Language {
    fn default() -> Self {
        Self::Ja
    }
}

impl Language {
    /// 言語に応じた文字列を返す
    pub fn select<'a>(self, ja: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::Ja => ja,
            Self::En => en,
        }
    }
}

static CURRENT_LANG: AtomicU8 = AtomicU8::new(0);

/// 現在の表示言語を設定する
pub fn set_language(lang: Language) {
    let v = match lang {
        Language::Ja => 0,
        Language::En => 1,
    };
    CURRENT_LANG.store(v, Ordering::Relaxed);
}

/// 現在の表示言語を取得する
pub fn current_language() -> Language {
    match CURRENT_LANG.load(Ordering::Relaxed) {
        1 => Language::En,
        _ => Language::Ja,
    }
}

/// 現在の表示言語が英語かどうかを返す
pub fn is_en() -> bool {
    current_language() == Language::En
}

/// 現在の表示言語に応じた静的文字列を返す
pub fn t(ja: &'static str, en: &'static str) -> &'static str {
    current_language().select(ja, en)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_language_select_and_global_state() {
        assert_eq!(Language::Ja.select("日本語", "English"), "日本語");
        assert_eq!(Language::En.select("日本語", "English"), "English");

        set_language(Language::En);
        assert!(is_en());
        assert_eq!(current_language(), Language::En);
        assert_eq!(t("保存", "Save"), "Save");

        set_language(Language::Ja);
        assert!(!is_en());
        assert_eq!(current_language(), Language::Ja);
        assert_eq!(t("保存", "Save"), "保存");
    }
}
