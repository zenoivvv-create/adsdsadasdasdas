//! Which music app the station plays: Spotify (the default) or Apple Music for Windows.
//!
//! `player = "spotify"`, `"apple_music"` or `"auto"` in vi_radio.toml. It is chosen once, at start-up, because the
//! station's name on the wheel is written once: `auto` takes Apple Music when it is running and Spotify is not,
//! otherwise Spotify. Everything app-specific that used to say "Spotify" (the media session to follow, the process
//! whose volume is lowered and whose audio is captured) asks this module.
use std::sync::atomic::{AtomicU8, Ordering};

/// True in this fork: it has no release channel of its own, so upstream's self-update (update.rs) would replace it
/// with the Spotify-only build. Updates are off in this build whatever vi_radio.toml says.
pub const FORK_BUILD: bool = true;

const SPOTIFY: u8 = 0;
const APPLE_MUSIC: u8 = 1;
static CURRENT: AtomicU8 = AtomicU8::new(SPOTIFY);

pub fn is_spotify() -> bool { CURRENT.load(Ordering::Relaxed) == SPOTIFY }

/// The station's name on the wheel (NAME_MAX in setup.rs is 256 bytes).
pub fn label() -> &'static str { if is_spotify() { "Spotify" } else { "Apple Music" } }

/// Is this media session (its SourceAppUserModelId) the chosen app? Apple Music for Windows is
/// `AppleInc.AppleMusicWin_...!App`; the older iTunes desktop app is `iTunes.exe`.
pub fn session_matches(app_id: &str) -> bool {
    let id = app_id.to_lowercase();
    if is_spotify() { id.contains("spotify") } else { id.contains("applemusic") || id.contains("itunes") }
}

/// Is this executable name (as in the process list) the chosen app?
pub fn exe_matches(exe: &str) -> bool {
    if is_spotify() { exe.eq_ignore_ascii_case("Spotify.exe") }
    else { exe.eq_ignore_ascii_case("AppleMusic.exe") || exe.eq_ignore_ascii_case("iTunes.exe") }
}

fn is_apple_exe(exe: &str) -> bool { exe.eq_ignore_ascii_case("AppleMusic.exe") || exe.eq_ignore_ascii_case("iTunes.exe") }
fn is_spotify_exe(exe: &str) -> bool { exe.eq_ignore_ascii_case("Spotify.exe") }

/// Is any running process one of these?
fn any_running(pred: fn(&str) -> bool) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let mut found = false;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap as isize == -1 { return false; }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            if pred(&String::from_utf16_lossy(&e.szExeFile[..n])) { found = true; break; }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    found
}

/// Apple Music for Windows is reported to put "Artist — Album" in the media session's artist field, sometimes with the
/// album field empty. The wheel wants the artist alone: returns (artist, album). With the album known, it is cut off
/// the end of the artist text only when it follows a dash there; with it unknown, only the em dash (" — ", which
/// artist names almost never contain) splits. Anything else is returned unchanged.
pub fn split_artist_album(artist: &str, album: &str) -> (String, String) {
    const SEPS: [&str; 3] = [" \u{2014} ", " \u{2013} ", " - "];
    let a = artist.trim();
    let al = album.trim();
    if !al.is_empty() {
        for sep in SEPS {
            if let Some(rest) = a.strip_suffix(&format!("{sep}{al}")) {
                if !rest.trim().is_empty() { return (rest.trim().to_string(), al.to_string()); }
            }
        }
        return (a.to_string(), al.to_string());
    }
    if let Some(i) = a.rfind(" \u{2014} ") {
        let (who, what) = (a[..i].trim(), a[i + " \u{2014} ".len()..].trim());
        if !who.is_empty() && !what.is_empty() { return (who.to_string(), what.to_string()); }
    }
    (a.to_string(), String::new())
}

#[cfg(test)]
mod tests {
    use super::split_artist_album as f;
    fn p(a: &str, b: &str) -> (String, String) { (a.to_string(), b.to_string()) }
    #[test]
    fn apple_music_artist_field() {
        assert_eq!(f("Daft Punk \u{2014} Discovery", ""), p("Daft Punk", "Discovery"));
        assert_eq!(f("Daft Punk \u{2014} Discovery", "Discovery"), p("Daft Punk", "Discovery"));
        assert_eq!(f("Daft Punk - Discovery", "Discovery"), p("Daft Punk", "Discovery"));
        assert_eq!(f("Tyler, The Creator \u{2014} IGOR", ""), p("Tyler, The Creator", "IGOR"));
        assert_eq!(f("A \u{2014} B \u{2014} The Album", ""), p("A \u{2014} B", "The Album"));
    }
    #[test]
    fn left_alone() {
        assert_eq!(f("Daft Punk", "Discovery"), p("Daft Punk", "Discovery"));
        assert_eq!(f("Daft Punk", ""), p("Daft Punk", ""));
        assert_eq!(f("Jay-Z", ""), p("Jay-Z", ""));
        assert_eq!(f("Mr. Oizo - Flat Beat", ""), p("Mr. Oizo - Flat Beat", "")); // plain hyphen needs a known album
        assert_eq!(f("", ""), p("", ""));
        assert_eq!(f(" \u{2014} Discovery", ""), p("\u{2014} Discovery", "")); // nothing before the dash: no split (text is trimmed)
        assert_eq!(f("Sigur R\u{f3}s", "( )"), p("Sigur R\u{f3}s", "( )"));
    }
}

/// Reads `player` from vi_radio.toml and fixes the choice for this game session. Called once at start-up, before the
/// station is named.
pub fn init() {
    let toml = std::fs::read_to_string(crate::our_dir().join("vi_radio.toml")).unwrap_or_default();
    let want = crate::link::toml_value(&toml, "player").unwrap_or_default();
    let want = want.trim_matches('"').trim_matches('\'');
    let apple = match want {
        "apple_music" | "applemusic" | "apple" | "itunes" => true,
        "auto" => any_running(is_apple_exe) && !any_running(is_spotify_exe),
        _ => false, // "spotify", missing or anything else: how it always worked
    };
    CURRENT.store(if apple { APPLE_MUSIC } else { SPOTIFY }, Ordering::SeqCst);
    crate::log(&format!("player: {} (player = \"{}\" in vi_radio.toml)", label(), if want.is_empty() { "spotify" } else { want }));
}
