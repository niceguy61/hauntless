use std::sync::atomic::{AtomicBool, Ordering};

static EN: AtomicBool = AtomicBool::new(false);

/// 화면 언어. 시작할 때와 설정에서 바꿀 때 정하고, `msg!`가 이 값을 따른다.
pub fn set(lang: &str) {
    EN.store(is_en(lang), Ordering::Relaxed);
}

pub fn en() -> bool {
    EN.load(Ordering::Relaxed)
}

/// 처음 실행할 때 쓸 언어. 시스템 언어가 한국어면 한국어, 그 밖에는 영어다.
pub fn system() -> &'static str {
    match sys_locale::get_locale() {
        Some(l) if !l.to_lowercase().starts_with("ko") => "en",
        _ => "ko",
    }
}

/// 화면에 보이는 문구를 지금 언어로 만든다. `format!`처럼 쓰되 한국어와 영어를 나란히 적는다.
macro_rules! msg {
    ($ko:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::en() {
            format!($en $(, $arg)*)
        } else {
            format!($ko $(, $arg)*)
        }
    };
}

pub fn is_en(lang: &str) -> bool {
    lang == "en"
}

pub fn tr(lang: &str, ko: &str, en: &str) -> String {
    if is_en(lang) {
        en.to_string()
    } else {
        ko.to_string()
    }
}
