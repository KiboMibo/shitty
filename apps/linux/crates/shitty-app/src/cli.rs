//! Command line: the eight st-compatible flags the Linux app implements
//! (plan Step 1a), ported from `options.cpp` `initialize()`/`loadConfigFile()`
//! and `main.cpp` print/exit order. No other st flag is implemented.

use std::collections::BTreeSet;
use std::path::PathBuf;

/// A print-and-quit action. Precedence is version → help → config,
/// independent of argument order (`options.cpp handlePrintOpts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Print {
    Version,
    Help,
    Config,
}

/// Parsed command line.
#[derive(Clone, Debug)]
pub struct Cli {
    /// Config file this process reads; recorded even when absent. Empty
    /// when neither `-config` nor XDG/HOME names one.
    pub config_path: PathBuf,
    /// `-config` was given: the file must open, else `parse` errors.
    pub config_required: bool,
    /// argv after `-e`, or the lone positional shell argument.
    pub command: Option<Vec<String>>,
    /// `-directory`, with `~` and `~/` expanded against `$HOME`.
    pub directory: Option<PathBuf>,
    pub quick: bool,
    pub toggle_quick: bool,
    pub print: Option<Print>,
    /// Config keys the command line overrode: `directory`, `quick`. The
    /// other six flags select files or actions, not config values.
    pub cli_keys: BTreeSet<String>,
}

/// `args` is the argument list **without** the program name
/// (`&std::env::args().collect::<Vec<_>>()[1..]`).
///
/// `Err` carries the full stderr message without the trailing newline:
/// the caller prints it (`eprintln!`) and exits 1.
pub fn parse(args: &[String]) -> Result<Cli, String> {
    let mut config_arg = None;
    let mut command = None;
    let mut directory = None;
    let mut quick = false;
    let mut toggle_quick = false;
    let mut version = false;
    let mut help = false;
    let mut print_config = false;
    let mut cli_keys = BTreeSet::new();
    let mut positional = Vec::new();

    let mut at = 0;
    while at < args.len() {
        let arg = args[at].as_str();
        // A lone "-" (or "+") is positional, as in options.cpp initialize().
        if (!arg.starts_with('-') && !arg.starts_with('+')) || arg == "-" || arg == "+" {
            positional.push(arg);
            at += 1;
            continue;
        }
        match arg {
            "-e" => {
                command = Some(args[at + 1..].to_vec());
                break;
            }
            "-config" | "-directory" => {
                at += 1;
                let value = args
                    .get(at)
                    .ok_or_else(|| format!("Error: {arg}: missing value; {arg} takes a value"))?;
                if arg == "-config" {
                    config_arg = Some(value.as_str());
                } else {
                    directory = Some(expand_home(value));
                    cli_keys.insert("directory".to_string());
                }
            }
            "-quick" => {
                quick = true;
                cli_keys.insert("quick".to_string());
            }
            "--toggle-quick" => toggle_quick = true,
            "-version" | "-v" => version = true,
            "-help" => help = true,
            "-printConfig" => print_config = true,
            _ => {
                return Err(format!(
                    "Error: unknown option {arg}!\nTry -help for usage options."
                ));
            }
        }
        at += 1;
    }

    // startup.cpp buildLaunchCommand: a lone positional names the shell;
    // more than one is ignored there, and here.
    if command.is_none() && positional.len() == 1 {
        command = Some(vec![positional[0].to_string()]);
    }

    let (config_path, config_required) = match config_arg {
        Some(path) => (PathBuf::from(path), true),
        None => (default_config_path(), false),
    };
    // loadConfigFile runs before handlePrintOpts in C++: a bad -config
    // errors even beside -version. fs::read matches readFileContent:
    // missing, unreadable and directory paths all fail.
    if config_required && std::fs::read(&config_path).is_err() {
        return Err(format!(
            "Error: cannot open config file {}!\nTry -help for usage options.",
            config_path.display()
        ));
    }

    let print = if version {
        Some(Print::Version)
    } else if help {
        Some(Print::Help)
    } else if print_config {
        Some(Print::Config)
    } else {
        None
    };

    Ok(Cli {
        config_path,
        config_required,
        command,
        directory,
        quick,
        toggle_quick,
        print,
        cli_keys,
    })
}

/// `-version` output; the caller prints it with a trailing newline.
pub fn version_string() -> String {
    format!(
        "Shitty {}\nCopyright (C) 2026 Shitty team",
        env!("SHITTY_VERSION")
    )
}

/// `-printConfig`: the shipped example config, embedded byte-for-byte.
pub fn example_config() -> &'static str {
    include_str!("../../../../../bin/st/shitty.toml")
}

/// `-help` listing; the caller prints `version_string()` first, as
/// `printUsage` does.
pub const USAGE: &str = "\
Usage:
  shitty [-option ...] [shell]

Options:
  -config PATH     Path to the TOML config file (default: $XDG_CONFIG_HOME/shitty/shitty.toml, else $HOME/.config/shitty/shitty.toml)
  -directory DIR   Working directory for the shell; ~ and a leading ~/ mean the home directory (default: the launcher's directory)
  -e CMD [ARG...]  Run CMD instead of the shell; everything after -e is its argv
  -quick           Run as a quick-terminal window, hidden at startup and toggled by quickHotkey (default: false)
  --toggle-quick   Toggle the quick terminal of a running shitty, then exit
  -version, -v     Print version and quit
  -printConfig     Print the shipped example config and quit
  -help            Print usage listing and quit
";

/// options.cpp loadConfigFile: XDG_CONFIG_HOME, else HOME/.config; empty
/// when neither is set. Empty env values count as unset.
fn default_config_path() -> PathBuf {
    if let Some(xdg) = non_empty_env("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("shitty/shitty.toml");
    }
    if let Some(home) = non_empty_env("HOME") {
        return PathBuf::from(home).join(".config/shitty/shitty.toml");
    }
    PathBuf::new()
}

fn non_empty_env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|value| !value.is_empty())
}

/// startup.cpp launchDirectory: `~` and `~/…` expand against $HOME; with
/// no HOME the text passes through as written, for the child to refuse.
fn expand_home(value: &str) -> PathBuf {
    if value == "~" || value.starts_with("~/") {
        if let Some(home) = non_empty_env("HOME") {
            // String concatenation, not Path::join: "~/x" must append to
            // the home, and join would treat "/x" as absolute.
            return PathBuf::from(home + &value[1..]);
        }
    }
    PathBuf::from(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn example_config_matches_shipped_file() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../bin/st/shitty.toml");
        let disk = std::fs::read_to_string(&path).unwrap();
        // Premise: an empty file would make byte-equality vacuous.
        assert!(!disk.is_empty());
        assert_eq!(example_config(), disk);
    }

    #[test]
    fn version_format_and_alias() {
        let stamp = env!("SHITTY_VERSION");
        assert!(!stamp.is_empty());
        assert_eq!(
            version_string(),
            format!("Shitty {stamp}\nCopyright (C) 2026 Shitty team")
        );
        assert_eq!(parse(&args(&["-version"])).unwrap().print, Some(Print::Version));
        assert_eq!(parse(&args(&["-v"])).unwrap().print, Some(Print::Version));
    }

    #[test]
    fn print_precedence_version_help_config() {
        assert_eq!(
            parse(&args(&["-printConfig", "-help", "-version"])).unwrap().print,
            Some(Print::Version)
        );
        assert_eq!(
            parse(&args(&["-printConfig", "-help"])).unwrap().print,
            Some(Print::Help)
        );
        assert_eq!(parse(&args(&["-printConfig"])).unwrap().print, Some(Print::Config));
        assert_eq!(parse(&args(&[])).unwrap().print, None);
    }

    #[test]
    fn dash_e_stops_parsing() {
        let cli = parse(&args(&["-e", "-config", "x", "-version"])).unwrap();
        assert_eq!(cli.command, Some(args(&["-config", "x", "-version"])));
        assert!(!cli.config_required);
        assert_eq!(cli.print, None);
        // Premise: the swallowed -config did not become the config path.
        assert_ne!(cli.config_path, PathBuf::from("x"));
        assert_eq!(parse(&args(&["-e"])).unwrap().command, Some(Vec::new()));
    }

    #[test]
    fn config_missing_file_error_text() {
        let path = std::env::temp_dir().join(format!("shitty-cli-{}-missing.toml", std::process::id()));
        let _ = std::fs::remove_file(&path);
        // Premise: the fixture really is absent.
        assert!(!path.exists());
        let err = parse(&args(&["-config", path.to_str().unwrap()])).unwrap_err();
        assert_eq!(
            err,
            format!(
                "Error: cannot open config file {}!\nTry -help for usage options.",
                path.display()
            )
        );
    }

    #[test]
    fn config_existing_file_is_required() {
        let path = std::env::temp_dir().join(format!("shitty-cli-{}-present.toml", std::process::id()));
        std::fs::write(&path, "fontsize = 17\n").unwrap();
        let cli = parse(&args(&["-config", path.to_str().unwrap()])).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(cli.config_required);
        assert_eq!(cli.config_path, path);
        assert!(cli.cli_keys.is_empty());
    }

    #[test]
    fn unknown_option_error_text() {
        assert_eq!(
            parse(&args(&["-bogus"])).unwrap_err(),
            "Error: unknown option -bogus!\nTry -help for usage options."
        );
        // The + disable form is not among the eight implemented flags.
        assert_eq!(
            parse(&args(&["+quick"])).unwrap_err(),
            "Error: unknown option +quick!\nTry -help for usage options."
        );
    }

    #[test]
    fn missing_value_error_text() {
        assert_eq!(
            parse(&args(&["-config"])).unwrap_err(),
            "Error: -config: missing value; -config takes a value"
        );
        assert_eq!(
            parse(&args(&["-directory"])).unwrap_err(),
            "Error: -directory: missing value; -directory takes a value"
        );
    }

    #[test]
    fn cli_keys_record_only_config_overrides() {
        let dir = std::env::temp_dir();
        let cli = parse(&args(&["-quick", "-directory", dir.to_str().unwrap()])).unwrap();
        assert_eq!(
            cli.cli_keys,
            BTreeSet::from(["directory".to_string(), "quick".to_string()])
        );
        let actions = parse(&args(&["--toggle-quick", "-version"])).unwrap();
        assert!(actions.toggle_quick);
        assert!(actions.cli_keys.is_empty());
    }

    #[test]
    fn lone_positional_names_the_shell() {
        assert_eq!(parse(&args(&["/bin/zsh"])).unwrap().command, Some(args(&["/bin/zsh"])));
        // buildLaunchCommand ignores extras without -e; parity.
        assert_eq!(parse(&args(&["a", "b"])).unwrap().command, None);
    }

    #[test]
    fn env_config_paths_and_tilde_expansion() {
        // Env is process-global: every env-sensitive assertion lives in
        // this one test, and the values are unique to this process so a
        // stale value cannot masquerade as a real home.
        let saved: Vec<(&str, Option<String>)> = ["XDG_CONFIG_HOME", "HOME"]
            .into_iter()
            .map(|key| (key, std::env::var(key).ok()))
            .collect();
        let xdg = format!("/tmp/shitty-cli-xdg-{}", std::process::id());
        let home = format!("/tmp/shitty-cli-home-{}", std::process::id());
        // Premise: the two reference paths are distinct and non-empty.
        assert_ne!(xdg, home);
        assert!(!xdg.is_empty() && !home.is_empty());

        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", &xdg);
            std::env::set_var("HOME", &home);
        }
        let cli = parse(&args(&[])).unwrap();
        assert_eq!(cli.config_path, PathBuf::from(&xdg).join("shitty/shitty.toml"));
        assert!(!cli.config_required);

        // Empty XDG counts as unset (options.cpp: xdg[0] != '\0').
        unsafe { std::env::set_var("XDG_CONFIG_HOME", "") };
        assert_eq!(
            parse(&args(&[])).unwrap().config_path,
            PathBuf::from(&home).join(".config/shitty/shitty.toml")
        );
        unsafe { std::env::remove_var("XDG_CONFIG_HOME") };
        assert_eq!(
            parse(&args(&[])).unwrap().config_path,
            PathBuf::from(&home).join(".config/shitty/shitty.toml")
        );

        // -directory: ~ and ~/ expand; ~foo and plain paths pass through.
        assert_eq!(
            parse(&args(&["-directory", "~/proj"])).unwrap().directory,
            Some(PathBuf::from(format!("{home}/proj")))
        );
        assert_eq!(
            parse(&args(&["-directory", "~"])).unwrap().directory,
            Some(PathBuf::from(&home))
        );
        assert_eq!(
            parse(&args(&["-directory", "~foo"])).unwrap().directory,
            Some(PathBuf::from("~foo"))
        );
        assert_eq!(
            parse(&args(&["-directory", "/srv"])).unwrap().directory,
            Some(PathBuf::from("/srv"))
        );

        // -config beats both env vars.
        let chosen = std::env::temp_dir().join(format!("shitty-cli-{}-chosen.toml", std::process::id()));
        std::fs::write(&chosen, "").unwrap();
        let cli = parse(&args(&["-config", chosen.to_str().unwrap()])).unwrap();
        assert_eq!(cli.config_path, chosen);
        assert!(cli.config_required);
        std::fs::remove_file(&chosen).unwrap();

        // Neither env var set: no path (C++ leaves configPath empty), and
        // a ~ with no home passes through as written.
        unsafe { std::env::remove_var("HOME") };
        assert_eq!(parse(&args(&[])).unwrap().config_path, PathBuf::new());
        assert_eq!(
            parse(&args(&["-directory", "~/x"])).unwrap().directory,
            Some(PathBuf::from("~/x"))
        );

        for (key, value) in saved {
            unsafe {
                match value {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }
}
