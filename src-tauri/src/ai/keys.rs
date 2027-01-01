//! API 키는 설정 파일이 아니라 운영체제의 자격 증명 저장소에 둔다.
//! (Windows 자격 증명 관리자, macOS 키체인)

const SERVICE: &str = "io.github.niceguy61.hauntless";

fn entry(provider: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, &format!("ai:{provider}")).map_err(explain)
}

fn explain(e: keyring::Error) -> String {
    msg!("운영체제의 자격 증명 저장소를 사용할 수 없습니다: {e}", "The system credential store is unavailable: {e}")
}

pub fn get(provider: &str) -> Result<Option<String>, String> {
    match entry(provider)?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(explain(e)),
    }
}

/// 빈 문자열을 저장하면 지운다.
pub fn set(provider: &str, key: &str) -> Result<(), String> {
    let entry = entry(provider)?;
    if !key.is_empty() {
        return entry.set_password(key).map_err(explain);
    }
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(explain(e)),
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    #[test]
    fn round_trip_in_the_os_store() {
        let name = format!("test-{}", uuid::Uuid::new_v4());
        assert_eq!(super::get(&name).unwrap(), None);
        super::set(&name, "value-1").unwrap();
        assert_eq!(super::get(&name).unwrap().as_deref(), Some("value-1"));
        super::set(&name, "").unwrap();
        assert_eq!(super::get(&name).unwrap(), None);
        super::set(&name, "").unwrap();
    }
}
