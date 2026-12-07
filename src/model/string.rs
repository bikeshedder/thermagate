use internment::Intern;

use crate::config::Language;

#[derive(Debug, Clone)]
pub struct MultilingualString {
    pub de: Intern<String>,
    pub en: Intern<String>,
}

impl MultilingualString {
    /// Returns the label for the configured language.
    pub fn get(&self, language: Language) -> &str {
        match language {
            Language::EN => self.en.as_str(),
            Language::DE => self.de.as_str(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_selects_label_for_language() {
        let s = MultilingualString {
            de: "Betriebsart".to_string().into(),
            en: "Operating mode".to_string().into(),
        };
        assert_eq!(s.get(Language::DE), "Betriebsart");
        assert_eq!(s.get(Language::EN), "Operating mode");
    }
}
