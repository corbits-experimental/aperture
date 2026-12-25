mod lab;
use lab::{sink, source};

struct Preferences {
    nickname: Option<String>,
    locale: Option<String>,
}

fn display_name(prefs: &Preferences) -> String {
    prefs
        .nickname
        .as_ref()
        .filter(|n| !n.is_empty())
        .map(|n| n.to_uppercase())
        .unwrap_or_else(|| "FRIEND".to_string())
}

fn main() {
    let prefs = Preferences {
        nickname: Some(source()),
        locale: None,
    };
    sink("greeting", format!("Hi {}", display_name(&prefs)));

    let locale = prefs.locale.clone().or_else(|| Some("en-GB".into()));
    sink("locale", locale);

    let initial_count = prefs.nickname.as_deref().map(str::len).unwrap_or(0);
    sink("name-length", initial_count);

    let chosen = prefs.locale.or(prefs.nickname).unwrap_or_default();
    sink("chosen-label", chosen);
}
