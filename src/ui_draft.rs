//! Profile JSON editing state is independent of egui widget visibility and translated labels.
use serde::{Serialize,de::DeserializeOwned};

#[derive(Default)]
pub struct JsonDraft {
    raw: String,
    canonical: Option<String>,
    valid: bool,
}
impl JsonDraft {
    pub fn edit<T:Serialize>(&mut self,value:&T)->&mut String {
        let canonical=serde_json::to_string(value).expect("profile JSON fields are serializable");
        if self.canonical.as_ref()!=Some(&canonical) {
            self.raw=canonical.clone();
            self.canonical=Some(canonical);
            self.valid=true;
        }
        &mut self.raw
    }
    pub fn apply<T:Serialize+DeserializeOwned>(&mut self,value:&mut T) {
        match serde_json::from_str::<T>(&self.raw) {
            Ok(parsed)=>{
                *value=parsed;
                self.canonical=Some(serde_json::to_string(value).expect("profile JSON fields are serializable"));
                self.valid=true;
            }
            Err(_)=>self.valid=false,
        }
    }
    pub fn invalid(&self)->bool {self.canonical.is_some()&&!self.valid}
}
#[derive(Default)]
pub struct ProfileDraft {
    pub endpoint_commit:Option<Option<mcp_tunnel_deck::mcp_health::Key>>,
    pub args:JsonDraft,
    pub env:JsonDraft,
    pub secret_env:JsonDraft,
}
impl ProfileDraft {
    pub fn init_endpoint(&mut self,p:&mcp_tunnel_deck::config::Profile){if self.endpoint_commit.is_none(){self.endpoint_commit=Some(mcp_tunnel_deck::mcp_health::Key::of(p));}}
    pub fn commit_endpoint(&mut self,p:&mcp_tunnel_deck::config::Profile)->bool{let key=mcp_tunnel_deck::mcp_health::Key::of(p);if self.endpoint_commit.as_ref()==Some(&key){return false;}self.endpoint_commit=Some(key.clone());key.is_some()}
    pub fn invalid(&self)->bool {self.args.invalid()||self.env.invalid()||self.secret_env.invalid()}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoint_commit_ignores_unchanged_invalid_and_equivalent_edits(){let mut p=mcp_tunnel_deck::config::Config::default().profiles.remove(0);let mut d=ProfileDraft::default();d.init_endpoint(&p);assert!(!d.commit_endpoint(&p));p.endpoint="http://127.0.0.1:".into();assert!(!d.commit_endpoint(&p));p.endpoint="http://127.0.0.1:9876/mcp".into();assert!(d.commit_endpoint(&p));assert!(!d.commit_endpoint(&p));p.probe_auth_secret="new-secret".into();assert!(d.commit_endpoint(&p));assert!(!d.commit_endpoint(&p));}
    #[test]
    fn invalid_edit_survives_frames_and_does_not_replace_saved_value() {
        let mut d=JsonDraft::default();
        let mut value=vec!["old".to_owned()];
        *d.edit(&value)="[".into();
        d.apply(&mut value);
        assert!(d.invalid());
        assert_eq!(value,vec!["old".to_owned()]);
        assert_eq!(d.edit(&value).as_str(),"[");
        assert!(d.invalid());
        *d.edit(&value)="[\"new\"]".into();
        d.apply(&mut value);
        assert!(!d.invalid());
        assert_eq!(value,vec!["new".to_owned()]);
    }
    #[test]
    fn explicit_value_replacement_discards_stale_raw_text() {
        let mut d=JsonDraft::default();
        let mut value=vec!["old".to_owned()];
        *d.edit(&value)="[".into();d.apply(&mut value);
        value.clear();
        assert_eq!(d.edit(&value).as_str(),"[]");
        assert!(!d.invalid());
    }
    #[test]
    fn remove_profile_keeps_remaining_drafts_attached() {
        let mut drafts=vec![ProfileDraft::default(),ProfileDraft::default()];
        let mut value:Vec<String>=vec![];
        *drafts[1].args.edit(&value)="[".into();
        drafts[1].args.apply(&mut value);
        assert!(!drafts[0].invalid());
        drafts.remove(0);
        assert!(drafts[0].invalid());
        assert_eq!(drafts[0].args.edit(&value).as_str(),"[");
    }
}
