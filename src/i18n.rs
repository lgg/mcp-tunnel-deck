use anyhow::{bail,Result};
use std::{collections::{BTreeMap,BTreeSet},path::Path};
pub struct Catalog{fallback:BTreeMap<String,String>,selected:BTreeMap<String,String>}
fn valid(code:&str)->bool{!code.is_empty()&&code.len()<=20&&code.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'-')}
impl Catalog{
    pub fn builtin(locale:&str)->Result<Self>{let fallback:BTreeMap<String,String>=serde_json::from_str(include_str!("../locales/en.json"))?;let selected=if locale=="ru"{serde_json::from_str(include_str!("../locales/ru.json"))?}else{fallback.clone()};Ok(Self{fallback,selected})}
    pub fn load(locale:&str,custom:&Path)->Result<Self>{Self::load_layers(locale,custom,custom,false)}
    pub fn load_portable(locale:&str,portable:&Path,data:&Path)->Result<Self>{Self::load_layers(locale,&portable.join("locales"),&data.join("locales"),true)}
    fn load_layers(locale:&str,bundled:&Path,custom:&Path,embedded_first:bool)->Result<Self>{
        if !valid(locale){bail!("Invalid locale code");}
        let fallback:BTreeMap<String,String>=serde_json::from_str(include_str!("../locales/en.json"))?;
        let base=locale.split('-').next().unwrap_or("en").to_ascii_lowercase();
        let mut selected=if base=="ru"{serde_json::from_str(include_str!("../locales/ru.json"))?}else{fallback.clone()};
        for (dir,skip_builtin) in [(bundled,embedded_first),(custom,false)]{for code in [base.as_str(),locale]{
            if skip_builtin&&matches!(code,"en"|"ru"){continue;}
            let path=dir.join(format!("{code}.json"));
            if path.exists(){if !crate::sessions::plain_file(&path){bail!("Locale catalog must be a regular file");}if std::fs::metadata(&path)?.len()>1024*1024{bail!("Locale catalog too large");}let map:BTreeMap<String,String>=serde_json::from_slice(&std::fs::read(path)?)?;selected.extend(map);}
        }}
        Ok(Self{fallback,selected})
    }
    pub fn dictionary(&self)->BTreeMap<String,String>{let mut out=self.fallback.clone();out.extend(self.selected.clone());out}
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

pub fn available_portable(portable:&Path,data:&Path)->Vec<String>{available(&portable.join("locales")).into_iter().chain(available(&data.join("locales"))).collect::<BTreeSet<_>>().into_iter().collect()}
#[cfg(test)]#[test]fn packaged_stale_locale_does_not_override_embedded(){let p=tempfile::tempdir().unwrap();let d=tempfile::tempdir().unwrap();std::fs::create_dir_all(p.path().join("locales")).unwrap();std::fs::write(p.path().join("locales/ru.json"),r#"{"start":"stale"}"#).unwrap();assert_eq!(Catalog::load_portable("ru",p.path(),d.path()).unwrap().get("start"),"Запустить");std::fs::create_dir_all(d.path().join("locales")).unwrap();std::fs::write(d.path().join("locales/ru.json"),r#"{"start":"custom"}"#).unwrap();assert_eq!(Catalog::load_portable("ru",p.path(),d.path()).unwrap().get("start"),"custom");}

#[cfg(test)]
#[test]fn locale_directory_is_rejected(){let d=tempfile::tempdir().unwrap();std::fs::create_dir(d.path().join("ru.json")).unwrap();assert!(Catalog::load("ru",d.path()).is_err());}

#[cfg(test)]#[test]fn locale_fallback_covers_all_builtin_keys(){let en=Catalog::builtin("en").unwrap();let ru=Catalog::builtin("ru").unwrap();for key in en.fallback.keys(){assert!(!en.get(key).trim().is_empty());assert!(!ru.get(key).trim().is_empty());}assert_eq!(en.fallback.keys().collect::<Vec<_>>(),ru.selected.keys().collect::<Vec<_>>());}
