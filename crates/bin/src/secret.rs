//! `crest secret`: stores, deletes and lists the secrets crest keeps in the
//! system keyring (service `crest`), without the UI.
//!
//! An entry crest stores itself is one crest may read: on macOS the
//! Keychain trusts the program that created an entry, so a secret stored
//! with `crest secret set` is read later without a password dialog, while
//! one stored with `security add-generic-password` asks on every start
//! until the user answers "Always Allow".

use std::io::{self, BufRead, IsTerminal, Write};
use std::process::{Command, Stdio};

use adapter_cloudflare::{ACCOUNT_NAME, TOKEN_NAME};
use adapter_web::BRAVE_KEY_NAME;
use domain::model::Account;
use platform::secrets;

use crate::args::SecretAction;

/// The entries crest reads on its own, besides the plugins' ones.
const KNOWN: [&str; 5] = [
    Account::Anthropic.key_name(),
    Account::OpenCode.key_name(),
    TOKEN_NAME,
    ACCOUNT_NAME,
    BRAVE_KEY_NAME,
];

/// Runs `action` and returns the exit code: 0 when done, 1 when the
/// keyring refused, 2 when the name or the value is not usable.
#[must_use]
pub fn run(action: &SecretAction) -> u8 {
    match action {
        SecretAction::Set { name } => set(name),
        SecretAction::Delete { name } => delete(name),
        SecretAction::List => list(),
    }
}

/// Whether crest reads an entry called `name`: one of its own keys or a
/// plugin's secret (`plugin:<plugin>:<name>`).
fn check_name(name: &str) -> Result<(), String> {
    let plugin_secret = name
        .strip_prefix("plugin:")
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(plugin, secret)| !plugin.is_empty() && !secret.is_empty());
    if KNOWN.contains(&name) || plugin_secret {
        return Ok(());
    }
    Err(format!(
        "crest reads no secret named `{name}`; use {} or plugin:<plugin>:<name>",
        KNOWN.join(", ")
    ))
}

fn set(name: &str) -> u8 {
    if let Err(message) = check_name(name) {
        eprintln!("error: {message}");
        return 2;
    }
    let value = match read_value(name) {
        Ok(value) => value,
        Err(err) => {
            eprintln!("error: cannot read the value: {err}");
            return 2;
        }
    };
    if value.is_empty() {
        eprintln!("error: the value is empty; nothing was stored");
        return 2;
    }
    match secrets::set(name, &value) {
        Ok(()) => {
            println!("stored {name} in the keyring");
            0
        }
        Err(err) => {
            eprintln!("error: the keyring refused: {err}");
            1
        }
    }
}

fn delete(name: &str) -> u8 {
    if let Err(message) = check_name(name) {
        eprintln!("error: {message}");
        return 2;
    }
    match secrets::delete(name) {
        Ok(true) => {
            println!("deleted {name} from the keyring");
            0
        }
        Ok(false) => {
            println!("the keyring has no {name}");
            0
        }
        Err(err) => {
            eprintln!("error: the keyring refused: {err}");
            1
        }
    }
}

fn list() -> u8 {
    let mut code = 0;
    for name in KNOWN {
        let state = match secrets::get(name) {
            Ok(Some(_)) => "stored".to_owned(),
            Ok(None) => "not stored".to_owned(),
            Err(err) => {
                code = 1;
                format!("unavailable ({err})")
            }
        };
        println!("{name}: {state}");
    }
    code
}

/// The first line of stdin, trimmed. On a terminal it asks for it and
/// hides what is typed.
fn read_value(name: &str) -> io::Result<String> {
    let stdin = io::stdin();
    let typed = stdin.is_terminal();
    let hidden = typed && echo(false);
    if typed {
        let note = if hidden { "" } else { " (shown as you type)" };
        eprint!("Value of {name}{note}: ");
        io::stderr().flush()?;
    }
    let mut line = String::new();
    let read = stdin.lock().read_line(&mut line);
    if hidden {
        echo(true);
        eprintln!();
    }
    read?;
    Ok(line.trim().to_owned())
}

/// Turns the terminal's echo on or off with `stty`; `false` where there is
/// none (Windows) or it fails.
fn echo(on: bool) -> bool {
    if cfg!(windows) {
        return false;
    }
    Command::new("stty")
        .arg(if on { "echo" } else { "-echo" })
        .stdin(Stdio::inherit())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_crest_reads_are_accepted() {
        for name in KNOWN {
            assert_eq!(check_name(name), Ok(()));
        }
        assert_eq!(check_name("plugin:jira:token"), Ok(()));
        assert_eq!(check_name("plugin:jira:api.token"), Ok(()));
        for name in [
            "",
            "ANTHROPIC_KEY",
            "plugin:jira",
            "plugin::token",
            "plugin:jira:",
            "mcp-oauth:docs",
        ] {
            let message = check_name(name).unwrap_err();
            assert!(message.contains("ANTHROPIC_API_KEY"), "{message}");
        }
    }
}
