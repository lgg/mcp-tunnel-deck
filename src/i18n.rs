use anyhow::{bail, Result};
use std::{collections::BTreeMap, path::Path};
pub struct Catalog { fallback: BTreeMap<String, String>, selected: BTreeMap<String, String> }
impl Catalog {
    pub fn load(locale: &str, custom: &Path) -> Result<Self> {
        let fallback: BTreeMap<String,String> = serde_json::from_str(include_str!("../locales/en.json"))?;
        let selected = match locale {
            "en" => fallback.clone(),
            "ru" => serde_json::from_str(include_str!("../locales/ru.json"))?,
            code if !code.is_empty() && code.len() <= 20 && code.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') => {
                let path = custom.join(format!("{code}.json"));
                if path.exists() { serde_json::from_slice(&std::fs::read(path)?)? } else { fallback.clone() }
            }
            _ => bail!("Invalid locale code"),
        };
        Ok(Self { fallback, selected })
    }
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.selected.get(key).or_else(|| self.fallback.get(key)).map(String::as_str).unwrap_or(key)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn builtin_keys_match() {
        let c = Catalog::load("ru", Path::new(".")).unwrap();
        assert_eq!(c.fallback.keys().collect::<Vec<_>>(), c.selected.keys().collect::<Vec<_>>());
    }
}
