use anyhow::Result;
use serde_json::Value;

use super::{capture, keys};
use crate::{
    options::{Mode, Options},
    process::run,
};

const MAX_BYTES: usize = 16 * 1024;

pub(crate) async fn discover(opts: &Options) -> Result<String> {
    if !opts.share_hyprland_bindings()
        || opts.mode != Mode::Linux
        || capture::current_compositor() != capture::Compositor::Hyprland
    {
        return Ok(String::new());
    }
    let data = run("hyprctl", &["-j", "binds"]).await?;
    Ok(shortcuts(serde_json::from_str(&data)?))
}

fn shortcut(bind: &Value) -> Option<(u32, String)> {
    let mask = u32::try_from(bind["modmask"].as_u64()?).ok()?;
    if mask & keys::SUPER_MASK == 0
        || mask & !(keys::SUPER_MASK | 1 | 4 | 8) != 0
        || bind["submap"].as_str().is_some_and(|s| !s.is_empty())
        || ["mouse", "release", "longPress", "catch_all"]
            .iter()
            .any(|field| bind[*field] == true)
    {
        return None;
    }
    let description = bind["description"].as_str()?.trim();
    if description.is_empty() || description.len() > 100 || description.contains(char::is_control) {
        return None;
    }
    let name = bind["key"].as_str()?.to_ascii_lowercase();
    let key = match name.as_str() {
        "return" => "enter",
        other => other,
    };
    if !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        || keys::key(key).is_none()
        || keys::modifier(key).is_ok()
    {
        return None;
    }
    let mut chord = String::from("cmd");
    for (bit, modifier) in [(4, "+ctrl"), (8, "+option"), (1, "+shift")] {
        if mask & bit != 0 {
            chord.push_str(modifier);
        }
    }
    Some((
        mask.count_ones(),
        format!("{chord}+{key} = {description}\n"),
    ))
}

fn shortcuts(binds: Vec<Value>) -> String {
    let mut lines: Vec<_> = binds.iter().filter_map(shortcut).collect();
    // Keep simpler shortcuts first when the user's keymap is large.
    lines.sort_unstable();
    lines.dedup();
    let mut out = String::new();
    for (_, line) in lines {
        if out.len() + line.len() <= MAX_BYTES {
            out.push_str(&line);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_described_super_keys_in_the_default_submap_are_shared() {
        let terminal = json!({"modmask":65,"key":"Return","description":"Open terminal",
            "dispatcher":"exec","arg":"private arguments"});
        let text = shortcuts(vec![
            terminal.clone(),
            terminal,
            json!({"modmask":64,"key":"3","description":"Focus workspace 3"}),
            json!({"modmask":72,"key":"T","description":"Toggle scratchpad"}),
            json!({"modmask":64,"key":"C","description":"Picker","submap":"picker"}),
            json!({"modmask":64,"key":"X","description":"Release","release":true}),
            json!({"modmask":64,"key":"mouse_down","description":"Scroll"}),
            json!({"modmask":64,"key":"Q","arg":"private"}),
            json!({"modmask":64,"key":"P","description":"Skip\nmultiple lines"}),
            json!({"modmask":4,"key":"L","description":"App command"}),
        ]);
        assert_eq!(
            text,
            "cmd+3 = Focus workspace 3\ncmd+option+t = Toggle scratchpad\ncmd+shift+enter = Open terminal\n"
        );
    }

    #[test]
    fn long_keymaps_preserve_complete_lines_and_simple_shortcuts() {
        let mut binds: Vec<_> = (0..500)
            .map(|i| json!({"modmask":77,"key":"A","description":format!("Switch to window number {i}")}))
            .collect();
        binds.push(json!({"modmask":64,"key":"1","description":"Focus workspace 1"}));
        let text = shortcuts(binds);
        assert!(text.starts_with("cmd+1 = Focus workspace 1\n"));
        assert!(text.len() <= MAX_BYTES && text.ends_with('\n'));
    }
}
