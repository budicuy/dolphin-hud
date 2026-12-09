//! Zero-allocation `#![no_std]` CLI argument parser for `dolphin-hud`.

/// Parsed CLI subcommand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliCmd {
    Doctor { json: bool },
    Version,
    ConfigPath,
    ConfigReset,
    Help,
}

/// CLI argument parsing error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgError {
    UnknownCommand,
    UnknownFlag,
    MissingConfigFlag,
    TooManyArgs,
}

impl ArgError {
    pub const fn message(self) -> &'static str {
        match self {
            Self::UnknownCommand => "error: unknown command (run `dolphin-hud --help`)\n",
            Self::UnknownFlag => "error: unknown flag (run `dolphin-hud --help`)\n",
            Self::MissingConfigFlag => {
                "error: `config` requires `--path` or `--reset` (run `dolphin-hud --help`)\n"
            }
            Self::TooManyArgs => "error: too many arguments (run `dolphin-hud --help`)\n",
        }
    }
}

/// Parses `argv`-style string slices (`args[0]` is the executable name).
pub fn parse_cli_args(args: &[&str]) -> Result<CliCmd, ArgError> {
    if args.len() <= 1 {
        return Ok(CliCmd::Help);
    }

    match args[1] {
        "doctor" => {
            if args.len() == 2 {
                Ok(CliCmd::Doctor { json: false })
            } else if args.len() == 3 && args[2] == "--json" {
                Ok(CliCmd::Doctor { json: true })
            } else if args.len() > 3 {
                Err(ArgError::TooManyArgs)
            } else {
                Err(ArgError::UnknownFlag)
            }
        }
        "version" | "--version" | "-V" => {
            if args.len() == 2 {
                Ok(CliCmd::Version)
            } else {
                Err(ArgError::TooManyArgs)
            }
        }
        "config" => {
            if args.len() == 2 {
                Err(ArgError::MissingConfigFlag)
            } else if args.len() > 3 {
                Err(ArgError::TooManyArgs)
            } else {
                match args[2] {
                    "--path" => Ok(CliCmd::ConfigPath),
                    "--reset" => Ok(CliCmd::ConfigReset),
                    _ => Err(ArgError::UnknownFlag),
                }
            }
        }
        "help" | "--help" | "-h" => Ok(CliCmd::Help),
        other if other.starts_with('-') => Err(ArgError::UnknownFlag),
        _ => Err(ArgError::UnknownCommand),
    }
}
