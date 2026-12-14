//! Shared platform-wide headless CLI diagnostics harness for all Nexa flagship apps.
//!
//! Gives every Nexa application uniform support for:
//! - `--launch-marks`: microsecond startup telemetry (`launch.state_ready`, `launch.tree_ready`)
//! - `--mem-reclaim`: OS working-set / heap reclamation + handle/thread telemetry
//! - `--tree`: generic headless semantic UI tree (`UiTreeNode`)
//! - `--a11y-tree`: AccessKit-schema-compatible accessibility tree (`A11yTreeUpdate`)
//! - `--plugin-hot [dir]`: live hot-reloadable plugin directory watcher snapshot
//! - `--virtual-window`: virtualized row-window calculation over `LiveShellData.rows`

use nexa_os::reclaim_on_rest;
use nexa_plugin::HotPluginWatcher;
use nexa_view_model::{
    dump_live_shell_tree, project_ui_tree, LaunchMarks, LiveShellData, VirtualList,
};
use std::path::PathBuf;
use std::time::Duration;

/// Returns `true` if `args` starts with a standard Nexa platform diagnostic flag.
pub fn is_platform_cli_flag(args: &[String]) -> bool {
    matches!(
        args.first().map(String::as_str),
        Some(
            "--mem-reclaim"
                | "--plugin-hot"
                | "--launch-marks"
                | "--tree"
                | "--a11y-tree"
                | "--virtual-window"
        )
    )
}

/// Executes a standard Nexa platform diagnostic command if requested in `args`.
///
/// Returns `Ok(true)` if a platform flag was handled and printed to stdout,
/// or `Ok(false)` if the caller should continue normal CLI/GUI execution.
pub fn try_handle_platform_cli<F>(
    app_title: &str,
    args: &[String],
    build_live: F,
) -> anyhow::Result<bool>
where
    F: FnOnce() -> anyhow::Result<LiveShellData>,
{
    let Some(first) = args.first().map(String::as_str) else {
        return Ok(false);
    };
    match first {
        "--mem-reclaim" => {
            let report = reclaim_on_rest();
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(true)
        }
        "--plugin-hot" => {
            let plugins_dir = args
                .get(1)
                .filter(|a| !a.starts_with('-'))
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("plugins"));
            let mut watcher = HotPluginWatcher::start(&plugins_dir, Duration::from_millis(250));
            let snap = watcher.snapshot();
            println!("{}", serde_json::to_string_pretty(&snap)?);
            watcher.stop();
            Ok(true)
        }
        "--launch-marks" => {
            let mut marks = LaunchMarks::start();
            let live = build_live()?;
            marks.mark("launch.state_ready");
            let _tree = dump_live_shell_tree(app_title, &live);
            marks.mark("launch.tree_ready");
            print!("{}", marks.format_lines());
            Ok(true)
        }
        "--tree" => {
            let live = build_live()?;
            let tree = dump_live_shell_tree(app_title, &live);
            println!("{}", serde_json::to_string_pretty(&tree)?);
            Ok(true)
        }
        "--a11y-tree" => {
            let live = build_live()?;
            let tree = dump_live_shell_tree(app_title, &live);
            let a11y = project_ui_tree(&tree);
            println!("{}", serde_json::to_string_pretty(&a11y)?);
            Ok(true)
        }
        "--virtual-window" => {
            let live = build_live()?;
            let vlist = VirtualList::fixed(live.rows.len(), 36.0, 4);
            let win = vlist.visible_range(0.0, 480.0);
            println!("{}", serde_json::to_string_pretty(&win)?);
            Ok(true)
        }
        _ => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_and_executes_platform_flags() {
        let non_platform = vec!["--headless".to_string()];
        assert!(!is_platform_cli_flag(&non_platform));
        assert!(
            !try_handle_platform_cli("Demo", &non_platform, || Ok(LiveShellData::default()))
                .unwrap()
        );

        for flag in [
            "--mem-reclaim",
            "--launch-marks",
            "--tree",
            "--a11y-tree",
            "--virtual-window",
        ] {
            let args = vec![flag.to_string()];
            assert!(is_platform_cli_flag(&args));
            let handled =
                try_handle_platform_cli("Demo App", &args, || Ok(LiveShellData::default()))
                    .unwrap();
            assert!(handled, "expected {flag} to be handled");
        }
    }
}
