use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Build a platform shell command: `cmd /C` on Windows, `sh -c` elsewhere.
pub fn shell(cmd: &str) -> Command {
    #[cfg(windows)]
    {
        let mut c = Command::new("cmd");
        c.args(["/C", cmd]);
        c.creation_flags(CREATE_NO_WINDOW);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("sh");
        c.args(["-c", cmd]);
        c
    }
}

/// 탐색기에서 연 것처럼 실행한다. `verb`가 `runas`이거나 프로그램이 요구하면 Windows가 관리자 권한을 물어본다.
#[cfg(windows)]
pub fn open(verb: &str, exe: &Path, args: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: isize,
            verb: *const u16,
            file: *const u16,
            args: *const u16,
            dir: *const u16,
            show: i32,
        ) -> isize;
    }
    const SW_SHOWNORMAL: i32 = 1;
    const ACCESS_DENIED: isize = 5;
    let wide = |s: &OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file, args) = (wide(OsStr::new(verb)), wide(exe.as_os_str()), wide(OsStr::new(args)));
    let dir = wide(exe.parent().unwrap_or(exe).as_os_str());
    let code = unsafe {
        ShellExecuteW(0, verb.as_ptr(), file.as_ptr(), args.as_ptr(), dir.as_ptr(), SW_SHOWNORMAL)
    };
    match code {
        33.. => Ok(()),
        ACCESS_DENIED => Err(msg!(
            "관리자 권한을 허용하지 않아 시작하지 않았습니다.",
            "Did not start because administrator access was not allowed."
        )),
        _ => Err(msg!(
            "프로그램을 실행하지 못했습니다 (코드 {code}).",
            "Could not start the program (code {code})."
        )),
    }
}

#[cfg(not(windows))]
pub fn open(_verb: &str, _exe: &Path, _args: &str) -> Result<(), String> {
    Err(msg!("Windows에서만 쓸 수 있습니다.", "Only available on Windows."))
}
