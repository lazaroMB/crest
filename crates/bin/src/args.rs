//! Command line of `crest`.

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use domain::permission::PermissionMode;

/// A coding agent in the terminal and in a GPUI window.
#[derive(Debug, Clone, PartialEq, Eq, Parser)]
#[command(name = "crest", version, args_conflicts_with_subcommands = true)]
pub struct Args {
    /// A command that runs instead of the window or a headless turn.
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Workspace to open. Without it the window starts in a new chat with
    /// no directory; headless runs use the current directory.
    #[arg(value_name = "DIR", conflicts_with = "workspace")]
    pub dir: Option<PathBuf>,

    /// Opens the window in the project picker instead of a chat.
    #[arg(long, conflicts_with_all = ["dir", "workspace", "headless"])]
    pub pick: bool,

    /// Workspace to open; same as the positional argument.
    #[arg(long, value_name = "DIR")]
    pub workspace: Option<PathBuf>,

    /// Runs a single turn with this prompt, without UI, printing the events.
    /// Without a prompt, together with `--implement` or `--research`.
    #[arg(long, value_name = "PROMPT", num_args = 0..=1, default_missing_value = "")]
    pub headless: Option<String>,

    /// In headless mode, implements the plan of a Spec: its folder (or its
    /// name in `.crest/specs/`) or the path to its `plan.json`. Gates are
    /// answered on stdin.
    #[arg(
        long,
        value_name = "PATH",
        requires = "headless",
        conflicts_with = "research"
    )]
    pub implement: Option<String>,

    /// In headless mode, runs the research flow on this problem until it
    /// writes its Spec (`resume` picks up the pending flow; `--quick` or
    /// `--deep` before the problem pick the depth or the 14-stage flow).
    /// Gates are answered on stdin.
    #[arg(
        long,
        value_name = "PROBLEM",
        requires = "headless",
        allow_hyphen_values = true
    )]
    pub research: Option<String>,

    /// In headless mode, simulates the solution of a Spec (its folder, its
    /// number or its path): prints the verdict of every scenario and the
    /// path of its `board.html`; exits with 0 only when all of them pass.
    #[arg(
        long,
        value_name = "SPEC",
        requires = "headless",
        conflicts_with_all = ["implement", "research"]
    )]
    pub simulate: Option<String>,

    /// Model for the turn: alias (`opus`), role (`plan`) or full id.
    #[arg(long, value_name = "ALIAS|ID")]
    pub model: Option<String>,

    /// Initial permission mode: ask, auto-edit or plan.
    #[arg(long, value_name = "MODE")]
    pub mode: Option<PermissionMode>,

    /// In headless mode, approves every action without asking.
    #[arg(long, requires = "headless")]
    pub yes: bool,

    /// Opens the window with a new session instead of resuming the
    /// workspace's last one.
    #[arg(long, conflicts_with = "headless")]
    pub new: bool,

    /// In headless mode, continues the workspace's last session (with its
    /// history) instead of starting a new one.
    #[arg(long = "continue", requires = "headless")]
    pub continue_session: bool,

    /// Trusts the MCP server NAME of the workspace's `.crest/init.lua` and
    /// starts it; remembered for this workspace. Repeatable.
    #[arg(long = "trust-mcp", value_name = "NAME")]
    pub trust_mcp: Vec<String>,

    /// Approves the capabilities (network, shell) that plugin NAME declares
    /// in `app.plugin{ capabilities = ... }`; remembered until they change.
    /// Repeatable.
    #[arg(long = "trust-plugin", value_name = "NAME")]
    pub trust_plugin: Vec<String>,
}

/// What `crest <command>` runs.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum Command {
    /// Manages the secrets crest keeps in the system keyring (service
    /// `crest`): API keys and plugin secrets.
    Secret {
        /// What to do.
        #[command(subcommand)]
        action: SecretAction,
    },
}

/// What `crest secret` does.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum SecretAction {
    /// Stores a secret; the value is read from stdin, or asked for (and
    /// not shown) on a terminal.
    Set {
        /// The entry: `ANTHROPIC_API_KEY`, `OPENCODE_API_KEY`,
        /// `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID`, `BRAVE_API_KEY`
        /// or `plugin:<plugin>:<name>`.
        #[arg(value_name = "NAME")]
        name: String,
    },
    /// Deletes a secret.
    Delete {
        /// The entry, as in `set`.
        #[arg(value_name = "NAME")]
        name: String,
    },
    /// Says which of crest's own keys are stored (never their values).
    List,
}

/// What a headless run does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadlessRun<'a> {
    /// One turn answering the prompt.
    Prompt(&'a str),
    /// The implementation flow of the plan named by the target.
    Implement(&'a str),
    /// The research flow of the problem (`resume`: the pending one).
    Research(&'a str),
    /// The simulation of the Spec named by the target.
    Simulate(&'a str),
}

impl Args {
    /// What `--headless` runs, if given.
    ///
    /// # Errors
    ///
    /// A message when `--headless` gets neither a prompt nor `--implement`,
    /// or both.
    pub fn headless_run(&self) -> Option<Result<HeadlessRun<'_>, &'static str>> {
        let prompt = self.headless.as_deref()?;
        let flow = match (
            self.implement.as_deref(),
            self.research.as_deref(),
            self.simulate.as_deref(),
        ) {
            (Some(target), _, _) => Some(HeadlessRun::Implement(target)),
            (None, Some(problem), _) => Some(HeadlessRun::Research(problem)),
            (None, None, Some(spec)) => Some(HeadlessRun::Simulate(spec)),
            (None, None, None) => None,
        };
        Some(match (prompt.trim().is_empty(), flow) {
            (false, None) => Ok(HeadlessRun::Prompt(prompt)),
            (true, Some(flow)) => Ok(flow),
            (true, None) => Err(
                "--headless needs a prompt, --implement <path>, --research <problem> or \
                     --simulate <spec>",
            ),
            (false, Some(_)) => Err(
                "--headless takes a prompt or a flow (--implement, --research, --simulate), \
                     not both",
            ),
        })
    }

    /// The workspace given on the command line, if any.
    #[must_use]
    pub fn workspace_dir(&self) -> Option<&PathBuf> {
        self.workspace.as_ref().or(self.dir.as_ref())
    }

    /// Whether the window starts in the project picker: only with
    /// `--pick`. Without a workspace it starts in a chat with no directory.
    #[must_use]
    pub fn wants_picker(&self) -> bool {
        self.pick
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    fn parse(args: &[&str]) -> Result<Args, clap::Error> {
        Args::try_parse_from(std::iter::once("crest").chain(args.iter().copied()))
    }

    #[test]
    fn simulate_runs_headless_alone() {
        let args = parse(&["--headless", "--simulate", "0003"]).unwrap();
        assert_eq!(args.headless_run(), Some(Ok(HeadlessRun::Simulate("0003"))));
        assert!(parse(&["--simulate", "0003"]).is_err(), "needs --headless");
        assert!(parse(&["--headless", "--simulate", "1", "--research", "x"]).is_err());
        let both = parse(&["--headless", "hola", "--simulate", "1"]).unwrap();
        assert!(both.headless_run().unwrap().is_err());
    }

    #[test]
    fn secret_is_a_command_of_its_own() {
        let set = parse(&["secret", "set", "BRAVE_API_KEY"]).unwrap();
        assert_eq!(
            set.command,
            Some(Command::Secret {
                action: SecretAction::Set {
                    name: "BRAVE_API_KEY".to_owned()
                }
            })
        );
        assert_eq!(set.dir, None);
        let list = parse(&["secret", "list"]).unwrap();
        assert_eq!(
            list.command,
            Some(Command::Secret {
                action: SecretAction::List
            })
        );
        assert!(parse(&["secret"]).is_err(), "needs an action");
        assert!(parse(&["secret", "set"]).is_err(), "needs a name");
        assert!(parse(&["--headless", "hola", "secret", "list"]).is_err());
        // A directory is still the positional argument.
        let dir = parse(&["./secret"]).unwrap();
        assert_eq!(dir.command, None);
        assert_eq!(dir.workspace_dir(), Some(&PathBuf::from("./secret")));
    }

    #[test]
    fn the_definition_is_consistent() {
        Args::command().debug_assert();
    }

    #[test]
    fn no_arguments_open_a_chat_and_not_the_project_picker() {
        let args = parse(&[]).unwrap();
        assert_eq!(args.workspace_dir(), None);
        assert!(!args.wants_picker());
        assert_eq!(args.headless, None);
        assert!(!args.yes);
    }

    #[test]
    fn pick_is_explicit_and_excludes_a_workspace() {
        assert!(parse(&["--pick"]).unwrap().wants_picker());
        assert!(!parse(&["/p"]).unwrap().wants_picker());
        assert!(!parse(&["--workspace", "/w"]).unwrap().wants_picker());
        assert!(parse(&["--pick", "/p"]).is_err());
        assert!(parse(&["--pick", "--workspace", "/w"]).is_err());
        assert!(parse(&["--pick", "--headless", "hola"]).is_err());
    }

    #[test]
    fn workspace_comes_from_the_flag_or_the_positional() {
        let flag = parse(&["--workspace", "/w"]).unwrap();
        assert_eq!(flag.workspace_dir(), Some(&PathBuf::from("/w")));
        let positional = parse(&["/p"]).unwrap();
        assert_eq!(positional.workspace_dir(), Some(&PathBuf::from("/p")));
        assert!(parse(&["/p", "--workspace", "/w"]).is_err());
    }

    #[test]
    fn headless_options_are_parsed() {
        let args = parse(&[
            "--headless",
            "explica main",
            "--model",
            "opus",
            "--mode",
            "auto-edit",
            "--yes",
        ])
        .unwrap();
        assert_eq!(args.headless.as_deref(), Some("explica main"));
        assert_eq!(args.model.as_deref(), Some("opus"));
        assert_eq!(args.mode, Some(PermissionMode::AutoEdit));
        assert!(args.yes);
    }

    #[test]
    fn implement_runs_headless_without_a_prompt() {
        let args = parse(&["--headless", "--implement", "0001-x"]).unwrap();
        assert_eq!(
            args.headless_run(),
            Some(Ok(HeadlessRun::Implement("0001-x")))
        );
        let prompt = parse(&["--headless", "hola"]).unwrap();
        assert_eq!(prompt.headless_run(), Some(Ok(HeadlessRun::Prompt("hola"))));
        assert!(
            parse(&["--headless"])
                .unwrap()
                .headless_run()
                .unwrap()
                .is_err()
        );
        let both = parse(&["--headless", "hola", "--implement", "x"]).unwrap();
        assert!(both.headless_run().unwrap().is_err());
        assert!(parse(&["--implement", "x"]).is_err());
        assert_eq!(parse(&[]).unwrap().headless_run(), None);
    }

    #[test]
    fn research_runs_headless_without_a_prompt() {
        let args = parse(&["--headless", "--research", "add suma mal"]).unwrap();
        assert_eq!(
            args.headless_run(),
            Some(Ok(HeadlessRun::Research("add suma mal")))
        );
        let deep = parse(&["--headless", "--research", "--deep login is slow"]).unwrap();
        assert_eq!(
            deep.headless_run(),
            Some(Ok(HeadlessRun::Research("--deep login is slow")))
        );
        assert!(parse(&["--research", "x"]).is_err());
        assert!(parse(&["--headless", "--research", "x", "--implement", "y"]).is_err());
        let both = parse(&["--headless", "hola", "--research", "x"]).unwrap();
        assert!(both.headless_run().unwrap().is_err());
    }

    #[test]
    fn trust_plugin_can_repeat() {
        assert!(parse(&[]).unwrap().trust_plugin.is_empty());
        let args = parse(&["--trust-plugin", "jira", "--trust-plugin", "gh"]).unwrap();
        assert_eq!(args.trust_plugin, ["jira", "gh"]);
    }

    #[test]
    fn trust_mcp_can_repeat() {
        assert!(parse(&[]).unwrap().trust_mcp.is_empty());
        let args = parse(&["--trust-mcp", "git", "--trust-mcp", "docs"]).unwrap();
        assert_eq!(args.trust_mcp, ["git", "docs"]);
    }

    #[test]
    fn new_is_for_the_window_and_continue_for_headless() {
        let args = parse(&[]).unwrap();
        assert!(!args.new && !args.continue_session);
        assert!(parse(&["--new"]).unwrap().new);
        assert!(
            parse(&["--headless", "hola", "--continue"])
                .unwrap()
                .continue_session
        );
        assert!(parse(&["--continue"]).is_err());
        assert!(parse(&["--new", "--headless", "hola"]).is_err());
    }

    #[test]
    fn invalid_mode_and_yes_without_headless_are_rejected() {
        assert!(parse(&["--mode", "yolo"]).is_err());
        assert!(parse(&["--yes"]).is_err());
    }
}
