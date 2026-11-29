//! The fixtures are written in each client's own format, from its source
//! (see the module's notes), and laid out in a temporary home: no test reads
//! a real client's folder.

use super::*;
use serde_json::json;

const VENCORD: &str = include_str!("fixtures/vencord-settings.json");
const BD_HEADER: &str = include_str!("fixtures/ViewIcons.plugin.js");
const BD_PLAIN: &str = include_str!("fixtures/Untitled.plugin.js");
const BD_CONFIG: &str = include_str!("fixtures/ViewIcons.config.json");
const BD_STABLE: &str = include_str!("fixtures/bd-plugins-stable.json");
const BD_CANARY: &str = include_str!("fixtures/bd-plugins-canary.json");

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A home with Vesktop, Equicord and BetterDiscord in it, as each lays its
/// files out on Linux.
fn home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config");
    write(&config.join("vesktop/settings/settings.json"), VENCORD);
    // Vesktop's own settings, beside Vencord's: not plugins.
    write(
        &config.join("vesktop/settings.json"),
        r#"{"minimizeToTray": true}"#,
    );
    write(&config.join("Equicord/settings/settings.json"), VENCORD);
    let bd = config.join("BetterDiscord");
    write(&bd.join("plugins/ViewIcons.plugin.js"), BD_HEADER);
    write(&bd.join("plugins/Untitled.plugin.js"), BD_PLAIN);
    write(&bd.join("plugins/ViewIcons.config.json"), BD_CONFIG);
    write(&bd.join("data/stable/plugins.json"), BD_STABLE);
    write(&bd.join("data/canary/plugins.json"), BD_CANARY);
    home
}

fn linux(home: &Path) -> Env {
    Env {
        home: Some(home.to_path_buf()),
        xdg_config: None,
        appdata: None,
        os: Os::Linux,
    }
}

#[test]
fn vencord_settings_give_plugins_without_the_clients_own_parts() {
    let (plugins, internal) = read_vencord(VENCORD).unwrap();
    let names: Vec<&str> = plugins.iter().map(|plugin| plugin.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "MessageLatency",
            "oneko",
            "ShowHiddenChannels",
            "SilentTyping",
            "SomePluginNobodyPorted",
            "ViewIcons"
        ]
    );
    // ChatInputButtonAPI, CommandsAPI, Settings, NoTrack.
    assert_eq!(internal, 4);
    let view = plugins
        .iter()
        .find(|plugin| plugin.name == "ViewIcons")
        .unwrap();
    assert!(view.enabled);
    assert_eq!(view.settings, json!({"format": "png", "imgSize": "2048"}));
    let latency = plugins
        .iter()
        .find(|plugin| plugin.name == "MessageLatency")
        .unwrap();
    assert!(!latency.enabled);
}

#[test]
fn a_file_that_isnt_vencords_is_refused_in_words() {
    assert!(read_vencord("not json").unwrap_err().contains("isn't JSON"));
    assert!(
        read_vencord(r#"{"minimizeToTray": true}"#)
            .unwrap_err()
            .contains("no plugins")
    );
}

#[test]
fn better_discord_names_come_from_the_header() {
    assert_eq!(better_discord_name(BD_HEADER).as_deref(), Some("ViewIcons"));
    assert_eq!(better_discord_name(BD_PLAIN), None);
    // The header must open the file, as BetterDiscord checks its first line.
    assert_eq!(better_discord_name("\n/**\n * @name Late\n */"), None);
    assert_eq!(
        better_discord_name("/**\n * @name   Spaced Name  \n * @version 1\n */").as_deref(),
        Some("Spaced Name")
    );
}

#[test]
fn better_discord_folders_say_which_are_on_in_any_channel() {
    let home = home();
    let plugins = read_better_discord(&home.path().join(".config/BetterDiscord")).unwrap();
    assert_eq!(plugins.len(), 2);
    let view = plugins
        .iter()
        .find(|plugin| plugin.name == "ViewIcons")
        .unwrap();
    // On in stable, off in canary: on.
    assert!(view.enabled);
    assert_eq!(view.settings["settings"]["format"], "webp");
    // No header: named by its file, and on by its file's name in canary.
    let plain = plugins
        .iter()
        .find(|plugin| plugin.name == "Untitled")
        .unwrap();
    assert!(plain.enabled);
    assert_eq!(plain.settings, json!({}));
}

#[test]
fn looking_finds_each_client_in_its_own_folder_and_nothing_else() {
    let home = home();
    let found = look(&linux(home.path()));
    let clients: Vec<(&str, Family)> = found
        .iter()
        .map(|client| (client.client.as_str(), client.family))
        .collect();
    assert_eq!(
        clients,
        [
            ("Equicord", Family::Equicord),
            ("Vesktop", Family::Vencord),
            ("BetterDiscord", Family::BetterDiscord)
        ]
    );
    assert_eq!(found[1].enabled(), 4);
}

#[test]
fn looking_in_an_empty_home_finds_nothing() {
    let home = tempfile::tempdir().unwrap();
    assert!(look(&linux(home.path())).is_empty());
}

#[test]
fn xdg_config_home_wins_on_linux() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    write(
        &elsewhere.path().join("Vencord/settings/settings.json"),
        VENCORD,
    );
    let env = Env {
        xdg_config: Some(elsewhere.path().to_path_buf()),
        ..linux(home.path())
    };
    let found = look(&env);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].client, "Vencord");
}

#[test]
fn windows_and_mac_look_where_electron_keeps_app_data() {
    let windows = Env {
        home: Some("C:/Users/a".into()),
        appdata: Some("C:/Users/a/AppData/Roaming".into()),
        xdg_config: None,
        os: Os::Windows,
    };
    let folders: Vec<PathBuf> = places(&windows)
        .into_iter()
        .map(|place| place.folder)
        .collect();
    assert!(folders.contains(&PathBuf::from("C:/Users/a/AppData/Roaming/Vencord")));
    assert!(folders.contains(&PathBuf::from("C:/Users/a/AppData/Roaming/BetterDiscord")));
    assert!(folders.contains(&PathBuf::from("C:/Users/a/AppData/Roaming/vesktop")));
    // No Flatpak folders off Linux.
    assert!(
        !folders
            .iter()
            .any(|folder| folder.to_string_lossy().contains(".var"))
    );
    let mac = Env {
        home: Some("/Users/a".into()),
        os: Os::Mac,
        ..Env::default()
    };
    let folders: Vec<PathBuf> = places(&mac).into_iter().map(|place| place.folder).collect();
    assert!(folders.contains(&PathBuf::from(
        "/Users/a/Library/Application Support/Equicord"
    )));
}

#[test]
fn a_chosen_folder_is_read_whichever_level_was_picked() {
    let home = home();
    let config = home.path().join(".config");
    for picked in [
        config.join("vesktop"),
        config.join("vesktop/settings"),
        config.join("vesktop/settings/settings.json"),
    ] {
        let found =
            read_chosen(&picked).unwrap_or_else(|error| panic!("{}: {error}", picked.display()));
        assert_eq!(found.family, Family::Vencord, "{}", picked.display());
        assert_eq!(found.plugins.len(), 6);
    }
    let equicord = read_chosen(&config.join("Equicord")).unwrap();
    assert_eq!(equicord.family, Family::Equicord);
    for picked in [
        config.join("BetterDiscord"),
        config.join("BetterDiscord/plugins"),
    ] {
        let found = read_chosen(&picked).unwrap();
        assert_eq!(found.family, Family::BetterDiscord);
        assert_eq!(found.plugins.len(), 2);
    }
    let empty = tempfile::tempdir().unwrap();
    assert!(read_chosen(empty.path()).is_err());
}

#[test]
fn reading_changes_nothing_in_their_folders() {
    let home = home();
    let before = snapshot(home.path());
    let _ = look(&linux(home.path()));
    let _ = read_chosen(&home.path().join(".config/BetterDiscord"));
    assert_eq!(snapshot(home.path()), before);
}

fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for entry in std::fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn names_match_across_case_spaces_and_dashes() {
    assert_eq!(key("Silent Typing"), "silenttyping");
    assert_eq!(key("silent-typing"), key("SilentTyping"));
    assert_eq!(key("view_icons"), key("ViewIcons"));
}

fn spec(json: Json) -> Spec {
    Spec::parse(&json).unwrap()
}

#[test]
fn a_plugin_is_matched_to_a_port_a_built_in_or_nothing() {
    let view = [Original {
        family: Some(Family::Vencord),
        name: "ViewIcons".into(),
    }];
    let latency = [Original {
        family: Some(Family::Vencord),
        name: "Message Latency".into(),
    }];
    let call_spec = spec(json!({"names": {"BetterDiscord": ["CallTimeCounter"]}}));
    let call = [Original {
        family: Some(Family::Vencord),
        name: "CallTimer".into(),
    }];
    let ports = [
        Candidate {
            originals: &view,
            spec: None,
            name: "View Icons",
        },
        Candidate {
            originals: &latency,
            spec: None,
            name: "Message Latency",
        },
        Candidate {
            originals: &call,
            spec: Some(&call_spec),
            name: "Call Timer",
        },
        Candidate {
            originals: &[],
            spec: None,
            name: "Oneko",
        },
    ];
    let natives = [
        Native {
            names: &[
                (Family::Vencord, "SilentTyping"),
                (Family::Equicord, "SilentTyping"),
            ],
        },
        // Yapfast has a call clock too, but the port is the whole plugin.
        Native {
            names: &[(Family::Vencord, "CallTimer")],
        },
    ];
    assert_eq!(
        find("ViewIcons", Family::Vencord, &ports, &natives),
        Match::Port(0)
    );
    // Equicord carries Vencord's plugins under their Vencord names.
    assert_eq!(
        find("viewicons", Family::Equicord, &ports, &natives),
        Match::Port(0)
    );
    assert_eq!(
        find("MessageLatency", Family::Vencord, &ports, &natives),
        Match::Port(1)
    );
    assert_eq!(
        find("CallTimeCounter", Family::BetterDiscord, &ports, &natives),
        Match::Port(2)
    );
    // A BetterDiscord plugin of a Vencord name still finds the port.
    assert_eq!(
        find("CallTimer", Family::BetterDiscord, &ports, &natives),
        Match::Port(2)
    );
    assert_eq!(
        find("oneko", Family::Vencord, &ports, &natives),
        Match::Port(3)
    );
    assert_eq!(
        find("SilentTyping", Family::Vencord, &ports, &natives),
        Match::BuiltIn(0)
    );
    assert_eq!(
        find("CallTimer", Family::Vencord, &ports, &natives),
        Match::Port(2)
    );
    assert_eq!(
        find("SomePluginNobodyPorted", Family::Vencord, &ports, &natives),
        Match::Missing
    );
    assert_eq!(find("", Family::Vencord, &ports, &natives), Match::Missing);
}

#[test]
fn an_import_map_turns_their_settings_into_ours() {
    let spec = spec(json!({
        "settings": {
            "Vencord": {
                "format": "format",
                "imgSize": {"to": "size", "how": "map", "map": {"1024": "1024", "2048": "2048"}},
                "colour": {"to": "ring", "how": "colour"},
                "users": {"to": "people", "how": "list"},
                "words": {"to": "rules", "how": "list", "field": "word"},
                "servers": {"to": "places", "how": "list", "prefix": "discord:"},
                "hide": {"to": "show", "how": "not"},
                "volume": {"to": "volume", "how": "scale", "factor": 100},
                "delay": {"to": "delay", "how": "number"},
                "tags": {"to": "tags", "how": "join"},
                "rules": {"to": "pairs", "how": "rows", "fields": {"find": "find", "replace": "with"}},
                "message": {"to": "message", "how": "replace", "replace": {"{{USER}}": "{user}"}},
                "nested.inner": "inner",
                "notOurs": {"to": "x", "how": "colour"},
                "mode": {"to": "mode", "how": "a later kind"}
            },
            "Equicord": "Vencord"
        }
    }));
    let theirs = json!({
        "format": "png",
        "imgSize": 2048,
        "colour": 0x5865f2,
        "users": "1, 2\n3",
        "words": ["a", "b"],
        "servers": ["10", "20"],
        "hide": true,
        "volume": 0.35,
        "delay": "250",
        "tags": ["x", "y"],
        "rules": [{"find": "a", "replace": "b", "enabled": true}],
        "message": "{{USER}} joined",
        "nested": {"inner": 4},
        "notOurs": "a colour of words",
        "leftOver": true
    });
    for family in [Family::Vencord, Family::Equicord] {
        let brought = translate(Some(&spec), family, &theirs);
        assert_eq!(
            Json::Object(brought.values.clone().into_iter().collect()),
            json!({
                "format": "png",
                "size": "2048",
                "ring": "#5865f2",
                "people": ["1", "2", "3"],
                "rules": [{"word": "a"}, {"word": "b"}],
                "places": ["discord:10", "discord:20"],
                "show": false,
                "volume": 35.0,
                "delay": 250.0,
                "tags": "x, y",
                "pairs": [{"find": "a", "with": "b"}],
                "message": "{user} joined",
                "inner": 4
            })
        );
        assert_eq!(brought.dropped, ["notOurs"]);
        assert_eq!(brought.unknown, ["leftOver"]);
    }
    // BetterDiscord has no map here: everything is unknown, nothing brought.
    let brought = translate(
        Some(&spec),
        Family::BetterDiscord,
        &json!({"settings": {"a": 1}}),
    );
    assert!(brought.values.is_empty());
    assert_eq!(brought.unknown, ["settings.a"]);
}

#[test]
fn better_discord_rules_are_paths_into_the_config() {
    let spec = spec(json!({"settings": {"BetterDiscord": {
        "settings.format": "format",
        "settings.colors.ring": {"to": "ring", "how": "colour"}
    }}}));
    let config: Json = serde_json::from_str(BD_CONFIG).unwrap();
    let brought = translate(Some(&spec), Family::BetterDiscord, &config);
    assert_eq!(brought.values["format"], "webp");
    assert_eq!(brought.values["ring"], "#5865f280");
    assert_eq!(brought.unknown, ["settings.size"]);
}

#[test]
fn colours_come_from_numbers_and_every_css_form() {
    assert_eq!(colour(&json!(0)).as_deref(), Some("#000000"));
    assert_eq!(colour(&json!(16_777_215)).as_deref(), Some("#ffffff"));
    assert_eq!(colour(&json!(16_777_216)), None);
    assert_eq!(colour(&json!("#ABC")).as_deref(), Some("#aabbcc"));
    assert_eq!(colour(&json!("#11223344")).as_deref(), Some("#11223344"));
    assert_eq!(
        colour(&json!("rgb(255, 0, 10)")).as_deref(),
        Some("#ff000a")
    );
    assert_eq!(colour(&json!("rgba(0,0,0,1)")).as_deref(), Some("#000000"));
    assert_eq!(
        colour(&json!("rgba(0 0 0 / 50%)")).as_deref(),
        Some("#00000080")
    );
    assert_eq!(colour(&json!("blue")), None);
    assert_eq!(colour(&json!("#12")), None);
}

#[test]
fn a_map_reads_numbers_and_switches_as_their_text() {
    let rule = Rule {
        to: "x".into(),
        how: How::Map([("true".into(), json!("on")), ("2".into(), json!("two"))].into()),
    };
    assert_eq!(rule.apply(&json!(true)), Some(json!("on")));
    assert_eq!(rule.apply(&json!(2)), Some(json!("two")));
    assert_eq!(rule.apply(&json!(2.0)), Some(json!("two")));
    assert_eq!(rule.apply(&json!(false)), None);
}

#[test]
fn a_spec_without_settings_still_names_and_compares_by_its_text() {
    let one = spec(json!({"names": {"Vencord": "PronounDB", "Nonsense": ["x"]}}));
    assert_eq!(
        one.names_for(Family::Vencord).collect::<Vec<_>>(),
        ["PronounDB"]
    );
    assert!(one.rules_for(Family::Vencord).is_empty());
    assert_eq!(
        one,
        spec(json!({"names": {"Vencord": "PronounDB", "Nonsense": ["x"]}}))
    );
    assert!(Spec::parse(&json!([])).is_err());
}

#[test]
fn a_number_past_a_settings_range_comes_over_at_its_nearest_end() {
    use crate::settings::{Kind, Range, nearest};
    let slider = Kind::Slider(Range {
        min: Some(1.0),
        max: Some(6.0),
        step: Some(1.0),
        default: 3.0,
    });
    assert_eq!(nearest(&slider, &json!(42)), Some(json!(6.0)));
    assert_eq!(nearest(&slider, &json!(-3)), Some(json!(1.0)));
    assert_eq!(nearest(&slider, &json!(2.4)), Some(json!(2.0)));
    let integer = Kind::Integer {
        min: Some(0),
        max: Some(10),
        step: None,
        default: 0,
    };
    assert_eq!(nearest(&integer, &json!(12.7)), Some(json!(10)));
    assert_eq!(nearest(&integer, &json!("12")), None);
    assert_eq!(nearest(&Kind::Bool { default: false }, &json!(1)), None);
}
