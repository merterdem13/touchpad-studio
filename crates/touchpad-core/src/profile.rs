use crate::config::AppConfig;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowSnapshot {
    pub exe_name: String,
    pub exe_path: String,
    pub title: String,
    pub covers_monitor: bool,
    pub is_shell: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchDecision {
    pub profile_id: String,
    pub is_game: bool,
    pub auto_lock_touchpad: bool,
}

const EXEMPT_NON_GAME_EXES: &[&str] = &[
    "explorer.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "applicationframehost.exe",
    "taskmgr.exe",
    "lockapp.exe",
    "code.exe",
    "devenv.exe",
    "windowsterminal.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "discord.exe",
    "spotify.exe",
    "touchpad-studio.exe",
    "touchpad-daemon.exe",
];

fn contains_ci(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    haystack.to_ascii_lowercase().contains(&needle.to_ascii_lowercase())
}

fn list_matches_exe(list: &[String], exe_lower: &str) -> bool {
    list.iter().any(|item| item.eq_ignore_ascii_case(exe_lower))
}

fn is_exempt_non_game(exe_lower: &str, config: &AppConfig) -> bool {
    EXEMPT_NON_GAME_EXES.iter().any(|&e| e == exe_lower)
        || list_matches_exe(&config.media_browsers, exe_lower)
        || list_matches_exe(&config.media_native_players, exe_lower)
}

pub fn evaluate_profile(snapshot: &WindowSnapshot, config: &AppConfig) -> MatchDecision {
    let exe_lower = snapshot.exe_name.to_ascii_lowercase();
    let path_lower = snapshot.exe_path.to_ascii_lowercase();
    let title_lower = snapshot.title.to_ascii_lowercase();

    // 1. Game profile (highest priority unless explicitly denylisted)
    let in_denylist = list_matches_exe(&config.game_denylist, &exe_lower);
    if !in_denylist {
        let in_allowlist = list_matches_exe(&config.game_allowlist, &exe_lower);
        let in_game_folder = config
            .game_folder_patterns
            .iter()
            .any(|p| !p.is_empty() && path_lower.contains(&p.to_ascii_lowercase()));
        let auto_game = config.game_auto_detect
            && snapshot.covers_monitor
            && !snapshot.is_shell
            && !is_exempt_non_game(&exe_lower, config);

        if in_allowlist || in_game_folder || auto_game {
            return MatchDecision {
                profile_id: "game".into(),
                is_game: true,
                auto_lock_touchpad: true,
            };
        }
    }

    // 2. Custom user-defined profiles (any profile other than built-ins)
    for profile in &config.profiles {
        if matches!(profile.id.as_str(), "desktop" | "media" | "game") {
            continue;
        }
        let exe_match = !profile.exe_names.is_empty()
            && list_matches_exe(&profile.exe_names, &exe_lower);
        let title_match = profile.title_keywords.is_empty()
            || profile
                .title_keywords
                .iter()
                .any(|kw| contains_ci(&title_lower, kw));
        let keyword_only_match = profile.exe_names.is_empty()
            && !profile.title_keywords.is_empty()
            && title_match;

        if (exe_match && title_match) || keyword_only_match {
            return MatchDecision {
                profile_id: profile.id.clone(),
                is_game: false,
                auto_lock_touchpad: false,
            };
        }
    }

    // 3. Media / Video profile
    let is_native_player = list_matches_exe(&config.media_native_players, &exe_lower);
    let is_browser_media = list_matches_exe(&config.media_browsers, &exe_lower)
        && config
            .media_title_keywords
            .iter()
            .any(|kw| contains_ci(&title_lower, kw));

    if is_native_player || is_browser_media {
        return MatchDecision {
            profile_id: "media".into(),
            is_game: false,
            auto_lock_touchpad: false,
        };
    }

    // 4. Desktop fallback
    MatchDecision {
        profile_id: "desktop".into(),
        is_game: false,
        auto_lock_touchpad: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProfileConfig;

    #[test]
    fn test_fullscreen_browser_youtube_matches_media_not_game() {
        let cfg = AppConfig::default_with_profiles();
        let snap = WindowSnapshot {
            exe_name: "chrome.exe".into(),
            exe_path: "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe".into(),
            title: "Rust Systems Programming - YouTube - Google Chrome".into(),
            covers_monitor: true,
            is_shell: false,
        };
        let decision = evaluate_profile(&snap, &cfg);
        assert_eq!(decision.profile_id, "media");
        assert!(!decision.is_game);
        assert!(!decision.auto_lock_touchpad);
    }

    #[test]
    fn test_borderless_unknown_3d_app_or_steam_path_matches_game_and_autolocks() {
        let cfg = AppConfig::default_with_profiles();
        let snap = WindowSnapshot {
            exe_name: "cs2.exe".into(),
            exe_path: "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Counter-Strike Global Offensive\\game\\bin\\win64\\cs2.exe".into(),
            title: "Counter-Strike 2".into(),
            covers_monitor: true,
            is_shell: false,
        };
        let decision = evaluate_profile(&snap, &cfg);
        assert_eq!(decision.profile_id, "game");
        assert!(decision.is_game);
        assert!(decision.auto_lock_touchpad);
    }

    #[test]
    fn test_explorer_desktop_matches_desktop_profile_even_when_covering_monitor() {
        let cfg = AppConfig::default_with_profiles();
        let snap = WindowSnapshot {
            exe_name: "explorer.exe".into(),
            exe_path: "C:\\Windows\\explorer.exe".into(),
            title: "Program Manager".into(),
            covers_monitor: true,
            is_shell: true,
        };
        let decision = evaluate_profile(&snap, &cfg);
        assert_eq!(decision.profile_id, "desktop");
        assert!(!decision.is_game);
    }

    #[test]
    fn test_custom_profile_beats_media_and_game_denylist_prevents_lock() {
        let mut cfg = AppConfig::default_with_profiles();
        cfg.game_denylist.push("godot.exe".into());
        cfg.profiles.push(ProfileConfig {
            id: "editing".into(),
            name: "Editing".into(),
            exe_names: vec!["vlc.exe".into()],
            title_keywords: vec!["timeline".into()],
            bindings: vec![],
        });

        let denied = WindowSnapshot {
            exe_name: "godot.exe".into(),
            exe_path: "C:\\Tools\\godot.exe".into(),
            title: "Game Editor".into(),
            covers_monitor: true,
            is_shell: false,
        };
        assert_eq!(evaluate_profile(&denied, &cfg).profile_id, "desktop");

        let custom = WindowSnapshot {
            exe_name: "vlc.exe".into(),
            exe_path: "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe".into(),
            title: "Clip Timeline - VLC".into(),
            covers_monitor: false,
            is_shell: false,
        };
        assert_eq!(evaluate_profile(&custom, &cfg).profile_id, "editing");
    }
}
