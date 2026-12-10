use anyhow::{bail,Result};
use std::{collections::{BTreeMap,BTreeSet},path::Path};
pub struct Catalog{fallback:BTreeMap<String,String>,selected:BTreeMap<String,String>}
fn valid(code:&str)->bool{!code.is_empty()&&code.len()<=20&&code.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'-')}
impl Catalog{
    pub fn load(locale:&str,custom:&Path)->Result<Self>{
        if !valid(locale){bail!("Invalid locale code");}
        let fallback:BTreeMap<String,String>=serde_json::from_str(include_str!("../locales/en.json"))?;
        let base=locale.split('-').next().unwrap_or("en").to_ascii_lowercase();
        let mut selected=if base=="ru"{serde_json::from_str(include_str!("../locales/ru.json"))?}else{fallback.clone()};
        for code in [base.as_str(),locale]{
            let path=custom.join(format!("{code}.json"));
            if path.exists(){if std::fs::metadata(&path)?.len()>1024*1024{bail!("Locale catalog too large");}let map:BTreeMap<String,String>=serde_json::from_slice(&std::fs::read(path)?)?;selected.extend(map);}
        }
        Ok(Self{fallback,selected})
    }
    pub fn get<'a>(&'a self,key:&'a str)->&'a str{self.selected.get(key).or_else(||self.fallback.get(key)).map(String::as_str).unwrap_or(key)}
}
pub fn available(custom:&Path)->Vec<String>{
    let mut codes=BTreeSet::from(["en".to_owned(),"ru".to_owned(),"system".to_owned()]);
    if let Ok(entries)=std::fs::read_dir(custom){for item in entries.flatten(){let p=item.path();if p.extension().and_then(|s|s.to_str())==Some("json"){if let Some(code)=p.file_stem().and_then(|s|s.to_str()){if valid(code){codes.insert(code.into());}}}}}
    codes.into_iter().collect()
}
#[cfg(test)]mod tests{use super::*;#[test]fn builtin_keys_match(){let c=Catalog::load("ru",Path::new(".")).unwrap();assert_eq!(c.fallback.keys().collect::<Vec<_>>(),c.selected.keys().collect::<Vec<_>>());}#[test]fn region_fallback(){let c=Catalog::load("ru-RU",Path::new(".")).unwrap();assert_eq!(c.get("start"),"Запустить");}}

#[cfg(test)]
#[test]fn custom_locale_without_code_changes(){let dir=tempfile::tempdir().unwrap();std::fs::write(dir.path().join("de.json"),r#"{"start":"Starten"}"#).unwrap();let cat=Catalog::load("de-DE",dir.path()).unwrap();assert_eq!(cat.get("start"),"Starten");assert!(available(dir.path()).contains(&"de".to_string()));}
