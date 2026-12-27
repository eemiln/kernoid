// SPDX-License-Identifier: MIT
//! The arguments of a program (feature `cli`): nested subcommands, options and positional arguments read into the
//! program's own types, with help, errors and suggestions. No dependency and no procedural macro.
//!
//! [`commands!`](crate::commands) turns a description into a type. A command is an enum's variant: its fields are its
//! arguments, the documentation is its help, and the handler matches on the variant – so a new command is a variant
//! and its arm, and the compiler asks for the arm.
//!
//! ```
//! use std::path::PathBuf;
//!
//! kernoid_runtime::commands! {
//!     /// Keeps notes.
//!     pub struct Notes {
//!         /// The settings file.
//!         #[arg(long, short = 'c', env = "NOTES_CONFIG", global)]
//!         config: Option<PathBuf>,
//!         #[arg(command)]
//!         command: Command,
//!     }
//! }
//!
//! kernoid_runtime::commands! {
//!     pub enum Command {
//!         /// Add a note.
//!         Add {
//!             /// What it says.
//!             text: String,
//!             #[arg(long = "tag")]
//!             tags: Vec<String>,
//!         },
//!         /// The newest notes.
//!         List {
//!             #[arg(long, default = "20")]
//!             limit: u32,
//!         },
//!     }
//! }
//!
//! let notes: Notes = kernoid_runtime::cli::read("notes", "1.0", ["add", "milk", "--tag=shop"], |_| None).unwrap();
//! assert!(matches!(notes.command, Command::Add { ref tags, .. } if tags == &["shop"]));
//! ```
//!
//! **Fields.** Without `#[arg(…)]`, or without `long` and `short`, a field is a positional argument. Its type says
//! the rest: `T` must be given (unless it has a default), `Option<T>` may be, `Vec<T>` may be repeated, `bool` is a
//! switch. `T` is anything with `FromStr`; a `PathBuf` takes any bytes the system allows.
//!
//! | In `#[arg(…)]` | |
//! |---|---|
//! | `long`, `long = "name"`, `short = 'n'` | an option, named like the field unless said |
//! | `env = "NAME"` | read from the environment when not given; an empty variable counts as not set |
//! | `default = "text"` | the value when not given |
//! | `required` | a `Vec` needs at least one |
//! | `set` | a `bool` that is given as `true` or `false` |
//! | `delimiter = ','` | one value may hold several |
//! | `values = &["a", "b"]` | the only values allowed; [`choices!`](crate::choices) makes an enum of them |
//! | `range = 1..=65535` | the whole numbers allowed |
//! | `requires = "other"`, `conflicts = "other"` | other fields of the command that must, or must not, be given too |
//! | `overrides = "other"` | of two options of the command the one given last counts (`--color`, `--no-color`); with the field itself, it may be given again |
//! | `required_unless = "other"` | an `Option` that must be given unless the other field is |
//! | `equals` | the value only after `=`, never as the next argument |
//! | `negative` | a value may be a negative number (`-13.4`) |
//! | `trailing` | a positional `Vec` that takes everything from its first value on, options too (`ssh HOST COMMAND…`) |
//! | `value_name = "PATH"` | the value's name in help |
//! | `hide` | left out of help |
//! | `global` | understood after every subcommand of the command, too |
//! | `secret` | its value never appears in an error |
//! | `command` | the field is the program's subcommand |
//! | `command, alone` | the same, and either it is given or the command's own arguments are |
//! | `flatten` | the field is a struct whose fields belong to this command |
//!
//! An option of the type `Option<Option<T>>` may be given with a value or without one: `--wait` is `Some(None)`,
//! `--wait 600` and `--wait=600` are `Some(Some(600))`. A subcommand of the type `Option<Command>` may be left out; the
//! command's own fields say what to do then. With `#[arg(command, alone)]` the subcommand and the command's own
//! arguments exclude each other (`list --all` or `list add`, not `list --all add`), but for `global` ones; what the
//! command requires – `required_unless`, `#[one_of(…)]` – it requires without a subcommand. A field that must have a
//! value (`T` without a default) has no place beside it.
//!
//! `#[command(…)]` on a variant changes the subcommand: `name = "rm"` calls it otherwise than the variant,
//! `alias = "del"` gives it another name, which help does not show, and `hide` leaves the subcommand out of help.
//!
//! `#[cfg(…)]` on a field or a variant, after its documentation, leaves it out as anywhere else.
//!
//! `#[one_of(a, b)]` on a struct: exactly one of these fields must be given.
//!
//! What a person typed in the wrong place may be a password: an argument that is not expected is counted in the error,
//! not repeated.

use std::{
    any::{Any, TypeId},
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fmt::{Display, Write as _},
    marker::PhantomData,
    ops::{Bound, RangeBounds},
    path::PathBuf,
    process::ExitCode,
    str::FromStr,
};

/// The width help is wrapped at.
const WIDTH: usize = 100;
/// The widest column of names beside their help.
const COLUMN: usize = 44;

/// Why a program ends before it began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Help or the version was asked for.
    Asked,
    /// The command needs a subcommand and got none; the text is its help.
    NoSubcommand,
    /// It cannot use the arguments; the text says what is wrong, and the usage.
    Wrong,
}

/// The end of the program before it began: help or the version asked for (0), or arguments it cannot use (2) – none
/// where a subcommand is needed, too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    pub why: Why,
    /// What to print: to standard output for 0, to standard error otherwise.
    pub text: String,
    /// The exit code.
    pub code: u8,
}

impl Stop {
    /// The same, with `code` for arguments the program cannot use – where 2 means something else to its callers.
    #[must_use]
    pub fn with_usage_code(mut self, code: u8) -> Self {
        if self.code != 0 {
            self.code = code;
        }
        self
    }

    /// Prints the text where it belongs; a closed pipe is no error.
    pub fn print(&self) -> ExitCode {
        use std::io::Write;
        let _ = if self.code == 0 {
            std::io::stdout().write_all(self.text.as_bytes())
        } else {
            std::io::stderr().write_all(self.text.as_bytes())
        };
        ExitCode::from(self.code)
    }
}

/// Prints a long text; whoever reads it may stop before its end (`| head`).
pub fn print_text(text: &str) {
    use std::io::Write;
    let _ = std::io::stdout().write_all(text.as_bytes());
}

/// Reads the arguments and environment of this process; prints and exits for help, the version and errors.
pub fn parse<T: Arguments>(name: &str, version: &str) -> T {
    match try_parse(name, version) {
        Ok(read) => read,
        Err(stop) => {
            stop.print();
            std::process::exit(stop.code.into())
        }
    }
}

/// As [`parse`], for a program that ends by itself: what it returns otherwise is printed with [`Stop::print`].
pub fn try_parse<T: Arguments>(name: &str, version: &str) -> Result<T, Stop> {
    read(name, version, std::env::args_os().skip(1), |name| std::env::var_os(name))
}

/// Reads `arguments` (without the program's name), with `environment` to look variables up.
pub fn read<T: Arguments>(
    name: &str,
    version: &str,
    arguments: impl IntoIterator<Item = impl Into<OsString>>,
    environment: impl Fn(&str) -> Option<OsString>,
) -> Result<T, Stop> {
    let program = program::<T>(name);
    let mut arguments = arguments.into_iter().map(Into::into);
    let mut reader =
        Reader { name, version, arguments: &mut arguments, environment: &environment, back: None, globals: Vec::new() };
    let matches = reader.command(&program, name, &[])?;
    T::read(&matches).map_err(|error| program.wrong(name, &error))
}

/// The description of a program: for documentation and tests.
pub fn program<T: Arguments>(name: &str) -> Command {
    T::describe(Command::new(name, &[T::ABOUT].concat()))
}

/// For a program's tests: where it differs from its kept `outline` ([`Command::outline`]) and `cases`. A case is a line
/// with the arguments, separated by spaces (`''` for an empty one), a tab, and what they are read as (`{:?}`) or
/// `exit` and the code; lines that begin with `#` are comments. No environment variable is set.
pub fn differences<T: Arguments + std::fmt::Debug>(name: &str, outline: &str, cases: &str) -> Vec<String> {
    differences_with(name, outline, cases, |arguments| read::<T>(name, "0", arguments, |_| None))
}

/// As [`differences`], for a program that does something to its arguments before or after [`read`].
pub fn differences_with<T: Arguments + std::fmt::Debug>(
    name: &str,
    outline: &str,
    cases: &str,
    read: impl Fn(Vec<OsString>) -> Result<T, Stop>,
) -> Vec<String> {
    let lines = |text: &str| -> Vec<String> {
        text.lines().filter(|line| !line.starts_with('#')).map(ToOwned::to_owned).collect()
    };
    let (kept, now) = (lines(outline), lines(&program::<T>(name).outline()));
    let mut differences: Vec<String> = kept
        .iter()
        .zip(&now)
        .filter(|(kept, now)| kept != now)
        .take(1)
        .map(|(kept, now)| format!("the outline says {kept:?}, the program {now:?}"))
        .collect();
    if differences.is_empty() && kept.len() != now.len() {
        differences.push(format!("the outline has {} lines, the program {}", kept.len(), now.len()));
    }
    for line in lines(cases) {
        let (arguments, expected) = line.split_once('\t').unwrap_or((&line, ""));
        let arguments = arguments.split(' ').filter(|a| !a.is_empty()).map(|a| if a == "''" { "" } else { a });
        let read = match read(arguments.map(OsString::from).collect()) {
            Ok(read) => format!("{read:?}"),
            Err(stop) => format!("exit {}", stop.code),
        };
        if read != expected {
            differences.push(format!("{line}\n    now: {read}"));
        }
    }
    differences
}

/// A struct whose fields are arguments. Implemented by [`commands!`](crate::commands).
pub trait Arguments: Sized {
    #[doc(hidden)]
    const ABOUT: &'static [&'static str];
    #[doc(hidden)]
    fn describe(command: Command) -> Command;
    #[doc(hidden)]
    fn read(matches: &Matches) -> Result<Self, String>;
}

/// An enum whose variants are subcommands. Implemented by [`commands!`](crate::commands).
pub trait Subcommands: Sized {
    /// Whether the command does without one.
    #[doc(hidden)]
    const OPTIONAL: bool = false;
    #[doc(hidden)]
    fn describe() -> Vec<Command>;
    #[doc(hidden)]
    fn read(matches: &Matches) -> Result<Self, String>;
}

impl<T: Subcommands> Subcommands for Option<T> {
    const OPTIONAL: bool = true;

    fn describe() -> Vec<Command> {
        T::describe()
    }

    fn read(matches: &Matches) -> Result<Self, String> {
        matches.subcommand.as_ref().map(|_| T::read(matches)).transpose()
    }
}

/// A command: its name, its help, its arguments or its subcommands.
#[derive(Debug, Clone)]
pub struct Command {
    pub name: String,
    /// Paragraphs; the first is shown in the list of commands.
    pub help: Vec<String>,
    pub args: Vec<Arg>,
    /// Groups of ids of which exactly one must be given.
    pub one_of: Vec<Vec<&'static str>>,
    pub subcommands: Vec<Command>,
    /// It does without a subcommand, too.
    pub subcommand_optional: bool,
    /// Either a subcommand or arguments of its own, but for global ones.
    pub subcommand_alone: bool,
    /// Other names it is called by.
    pub aliases: Vec<&'static str>,
    /// Left out of help.
    pub hidden: bool,
    /// The variant it is.
    id: String,
}

/// An argument of a command.
#[derive(Debug, Clone)]
pub struct Arg {
    /// The field.
    pub id: &'static str,
    pub help: Vec<String>,
    pub long: Option<String>,
    pub short: Option<char>,
    pub env: Option<&'static str>,
    pub default: Option<&'static str>,
    pub values: Option<&'static [&'static str]>,
    /// The smallest and the largest whole number.
    pub range: Option<(Option<i128>, Option<i128>)>,
    pub requires: Vec<&'static str>,
    pub conflicts: Vec<&'static str>,
    pub delimiter: Option<char>,
    pub required: bool,
    /// Takes no value: given or not.
    pub switch: bool,
    pub repeated: bool,
    pub global: bool,
    pub secret: bool,
    /// Options this one takes the place of, and the other way round: the last given counts.
    pub overrides: Vec<&'static str>,
    /// Required unless one of these is given.
    pub required_unless: Vec<&'static str>,
    /// Its value may be left out.
    pub optional_value: bool,
    /// Its value follows `=`.
    pub equals: bool,
    pub negative: bool,
    pub trailing: bool,
    /// Left out of help.
    pub hidden: bool,
    value_name: Option<&'static str>,
    set: bool,
    check: fn(&OsStr) -> Result<(), String>,
}

/// The paragraphs of documentation lines.
fn paragraphs(lines: &[&str]) -> Vec<String> {
    let mut all = vec![String::new()];
    for line in lines.iter().map(|line| line.trim()) {
        let last = all.last_mut().expect("never empty");
        if line.is_empty() {
            all.push(String::new());
        } else {
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(line);
        }
    }
    all.retain(|paragraph| !paragraph.is_empty());
    all
}

/// `AppPassword`, `app_password` → `app-password`.
fn kebab(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c == '_' {
            out.push('-');
        } else if c.is_uppercase() {
            if !out.is_empty() {
                out.push('-');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

impl Command {
    /// A command by its name or its variant's.
    pub fn new(name: &str, help: &[&str]) -> Self {
        Self {
            name: kebab(name),
            help: paragraphs(help),
            args: Vec::new(),
            one_of: Vec::new(),
            subcommands: Vec::new(),
            subcommand_optional: false,
            subcommand_alone: false,
            aliases: Vec::new(),
            hidden: false,
            id: kebab(name),
        }
    }

    /// Called otherwise than its variant.
    #[must_use]
    pub fn name(mut self, name: &str) -> Self {
        self.name = name.to_owned();
        self
    }

    /// Another name for it.
    #[must_use]
    pub fn alias(mut self, name: &'static str) -> Self {
        self.aliases.push(name);
        self
    }

    /// Leaves it out of help.
    #[must_use]
    pub fn hide(mut self) -> Self {
        self.hidden = true;
        self
    }

    #[must_use]
    pub fn arg(mut self, arg: Arg) -> Self {
        self.args.push(arg);
        self
    }

    #[must_use]
    pub fn one_of(mut self, ids: &[&'static str]) -> Self {
        self.one_of.push(ids.to_vec());
        self
    }

    #[must_use]
    pub fn subcommands(mut self, subcommands: Vec<Command>) -> Self {
        self.subcommands = subcommands;
        self
    }

    /// Whether the command does without a subcommand, too.
    #[must_use]
    pub fn optional(mut self, optional: bool) -> Self {
        self.subcommand_optional = optional;
        self
    }

    /// Whether a subcommand and arguments of the command's own exclude each other.
    #[must_use]
    pub fn alone(mut self, alone: bool) -> Self {
        self.subcommand_alone = alone;
        self
    }

    /// The options understood below this command: its own global ones, and those of the commands above it.
    fn globals(&self, above: &[Arg]) -> Vec<Arg> {
        let mut all: Vec<Arg> = self.args.iter().filter(|arg| arg.global).cloned().collect();
        let own = all.len();
        for arg in above {
            if !all[..own].iter().any(|own| own.id == arg.id || (own.long.is_some() && own.long == arg.long)) {
                all.push(arg.clone());
            }
        }
        all
    }

    /// The subcommand called `name`, by its name or an alias.
    pub fn subcommand(&self, name: &str) -> Option<&Command> {
        self.subcommands.iter().find(|command| command.name == name || command.aliases.contains(&name))
    }

    /// The interface as text, a line per command and argument: a program keeps it as test data ([`differences`]), so
    /// that no command, option, default or variable goes or changes unnoticed.
    pub fn outline(&self) -> String {
        fn walk(command: &Command, path: &str, out: &mut String) {
            let mut notes = String::new();
            for alias in &command.aliases {
                let _ = write!(notes, " alias={alias}");
            }
            if command.hidden {
                notes.push_str(" hidden");
            }
            if command.subcommand_optional {
                notes.push_str(" optional-subcommand");
            }
            if command.subcommand_alone {
                notes.push_str(" subcommand-alone");
            }
            let _ = writeln!(out, "{}{notes}", if path.is_empty() { "(program)" } else { path });
            for arg in &command.args {
                let _ = match &arg.long {
                    Some(long) => write!(out, "  --{long}"),
                    None => write!(out, "  <{}>", arg.id),
                };
                for (said, text) in [
                    (arg.short.is_some(), format!(" -{}", arg.short.unwrap_or_default())),
                    (arg.required, " required".into()),
                    (arg.range.is_some(), format!(" range={}", arg.allowed().unwrap_or_default().replace(' ', "-"))),
                    (arg.switch, " switch".into()),
                    (arg.repeated, " repeated".into()),
                    (arg.delimiter.is_some(), format!(" delimiter={}", arg.delimiter.unwrap_or_default())),
                    (arg.optional_value, " optional-value".into()),
                    (arg.equals, " equals".into()),
                    (arg.negative, " negative".into()),
                    (arg.trailing, " trailing".into()),
                    (arg.hidden, " hidden".into()),
                    (arg.env.is_some(), format!(" env={}", arg.env.unwrap_or_default())),
                    (arg.default.is_some(), format!(" default={}", arg.default.unwrap_or_default())),
                ] {
                    if said {
                        out.push_str(&text);
                    }
                }
                out.push('\n');
            }
            for sub in &command.subcommands {
                walk(sub, format!("{path} {}", sub.name).trim_start(), out);
            }
        }
        let mut out = String::new();
        walk(self, "", &mut out);
        out
    }

    fn find(&self, id: &str) -> &Arg {
        self.args.iter().find(|arg| arg.id == id).unwrap_or_else(|| panic!("{} has no argument {id}", self.name))
    }

    /// The help of the command called as `path`; `globals` are the options of the commands above it.
    fn help(&self, path: &str, globals: &[Arg], version: bool) -> String {
        let mut out = String::new();
        for paragraph in &self.help {
            wrap(&mut out, paragraph, 0);
            out.push('\n');
        }
        let _ = writeln!(out, "{}", self.usage(path));
        if self.subcommands.iter().any(|command| !command.hidden) {
            let mut rows: Vec<(String, String)> = self
                .subcommands
                .iter()
                .filter(|command| !command.hidden)
                .map(|command| (command.name.clone(), command.help.first().cloned().unwrap_or_default()))
                .collect();
            rows.push(("help".into(), "Print the help of a command".into()));
            table(&mut out, "Commands", &rows);
        }
        let positional: Vec<_> =
            self.args.iter().filter(|a| a.is_positional() && !a.hidden).map(|a| (a.label(), a.described())).collect();
        table(&mut out, "Arguments", &positional);
        let mut options: Vec<_> = self
            .args
            .iter()
            .chain(globals)
            .filter(|a| !a.is_positional() && !a.hidden)
            .map(|a| {
                let short = a.short.map_or_else(|| "    ".to_owned(), |c| format!("-{c}, "));
                (format!("{short}{}", a.label()), a.described())
            })
            .collect();
        options.push(("-h, --help".into(), "Print help".into()));
        if version {
            options.push(("-V, --version".into(), "Print the version".into()));
        }
        table(&mut out, "Options", &options);
        out
    }

    /// The end of a program that finds arguments wrong by itself, after they were read: `message` and the usage of the
    /// command called as `path`, as for every other error.
    pub fn wrong(&self, path: &str, message: &str) -> Stop {
        let usage = self.usage(path);
        let text = format!("error: {message}\n\n{usage}\n\nFor more information, try '--help'.\n");
        Stop { why: Why::Wrong, text, code: 2 }
    }

    /// How the command is called, `path` being its name with those of the commands above it:
    /// `Usage: notes list [OPTIONS]`, without a line break at the end. Where a subcommand stands
    /// [alone](Self::subcommand_alone), a second line has it.
    pub fn usage(&self, path: &str) -> String {
        let mut out = format!("Usage: {path}");
        let grouped = |id: &str| self.one_of.iter().flatten().any(|other| *other == id);
        if self.args.iter().any(|a| !a.is_positional() && !a.hidden && !a.required && !grouped(a.id)) {
            out.push_str(" [OPTIONS]");
        }
        for arg in self.args.iter().filter(|a| !a.is_positional() && a.required) {
            let _ = write!(out, " {}{}", arg.label(), if arg.repeated { "..." } else { "" });
        }
        for group in &self.one_of {
            let labels: Vec<_> = group.iter().map(|id| self.find(id).label()).collect();
            let _ = write!(out, " <{}>", labels.join("|"));
        }
        for arg in self.args.iter().filter(|a| a.is_positional() && (a.required || !a.hidden)) {
            let _ = match (arg.required, arg.repeated) {
                (true, false) => write!(out, " {}", arg.label()),
                (true, true) => write!(out, " {}...", arg.label()),
                (false, repeated) => write!(out, " [{}]{}", arg.named_value(), if repeated { "..." } else { "" }),
            };
        }
        if self.subcommand_alone {
            let _ = write!(out, "\n       {path} <COMMAND>");
        } else if !self.subcommands.is_empty() {
            out.push_str(if self.subcommand_optional { " [COMMAND]" } else { " <COMMAND>" });
        }
        out
    }
}

/// Writes `text` wrapped, every line after the first indented; ends with a line break.
fn wrap(out: &mut String, text: &str, indent: usize) {
    let mut width = indent;
    for (i, word) in text.split_whitespace().enumerate() {
        let length = word.chars().count();
        if i > 0 && width + 1 + length > WIDTH {
            let _ = write!(out, "\n{:indent$}", "");
            width = indent;
        } else if i > 0 {
            out.push(' ');
            width += 1;
        }
        out.push_str(word);
        width += length;
    }
    out.push('\n');
}

fn table(out: &mut String, title: &str, rows: &[(String, String)]) {
    if rows.is_empty() {
        return;
    }
    let _ = write!(out, "\n{title}:\n");
    let length = |name: &str| name.chars().count();
    let column = rows.iter().map(|(name, _)| length(name)).filter(|n| *n <= COLUMN).max().unwrap_or(0);
    for (name, help) in rows {
        let _ = write!(out, "  {name}");
        if help.is_empty() {
            out.push('\n');
            continue;
        }
        if length(name) > column {
            let _ = write!(out, "\n{:column$}    ", "");
        } else {
            let _ = write!(out, "{:1$}", "", column - length(name) + 2);
        }
        wrap(out, help, column + 4);
    }
}

fn anything(_: &OsStr) -> Result<(), String> {
    Ok(())
}

impl Arg {
    /// An argument for the field `id`, positional until it gets a name.
    pub fn new(id: &'static str, help: &[&str]) -> Self {
        Self {
            id,
            help: paragraphs(help),
            long: None,
            short: None,
            env: None,
            default: None,
            values: None,
            range: None,
            requires: Vec::new(),
            conflicts: Vec::new(),
            delimiter: None,
            required: false,
            switch: false,
            repeated: false,
            global: false,
            secret: false,
            overrides: Vec::new(),
            required_unless: Vec::new(),
            optional_value: false,
            equals: false,
            negative: false,
            trailing: false,
            hidden: false,
            value_name: None,
            set: false,
            check: anything,
        }
    }

    fn is_positional(&self) -> bool {
        self.long.is_none() && self.short.is_none()
    }

    fn named_value(&self) -> String {
        if let Some(name) = self.value_name {
            return name.to_owned();
        }
        self.long.as_deref().unwrap_or(self.id).replace('-', "_").to_uppercase()
    }

    fn in_range(&self, raw: &OsStr) -> Result<(), String> {
        let (Some((from, to)), Some(allowed)) = (self.range, self.allowed()) else { return Ok(()) };
        let number: Option<i128> = raw.to_str().and_then(|text| text.parse().ok());
        let within = |n: i128| from.is_none_or(|from| n >= from) && to.is_none_or(|to| n <= to);
        if number.is_some_and(within) { Ok(()) } else { Err(allowed) }
    }

    /// Its range in words.
    fn allowed(&self) -> Option<String> {
        match self.range? {
            (Some(from), Some(to)) => Some(format!("{from} to {to}")),
            (Some(from), None) => Some(format!("at least {from}")),
            (None, Some(to)) => Some(format!("at most {to}")),
            (None, None) => None,
        }
    }

    /// Whether `raw`, which begins with `-`, is a value of it all the same.
    fn takes(&self, raw: &OsStr) -> bool {
        self.negative && is_number(raw)
    }

    /// `--name <NAME>`, `--name [<NAME>]`, `--switch`, `<NAME>`.
    fn label(&self) -> String {
        let name = match (&self.long, self.short) {
            (Some(long), _) => format!("--{long}"),
            (None, Some(short)) => format!("-{short}"),
            (None, None) => return format!("<{}>", self.named_value()),
        };
        let value = self.named_value();
        match (self.switch, self.optional_value, self.equals) {
            (true, ..) => name,
            (_, true, true) => format!("{name}[=<{value}>]"),
            (_, true, false) => format!("{name} [<{value}>]"),
            (_, false, true) => format!("{name}=<{value}>"),
            (_, false, false) => format!("{name} <{value}>"),
        }
    }

    fn described(&self) -> String {
        let mut out = self.help.join(" ");
        let mut note = |text: String| {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&text);
        };
        if let Some(values) = self.values {
            note(format!("[one of: {}]", values.join(", ")));
        }
        if let Some(range) = self.allowed() {
            note(format!("[{range}]"));
        }
        if let Some(env) = self.env {
            note(format!("[env: {env}]"));
        }
        if let Some(default) = self.default {
            note(format!("[default: {default}]"));
        }
        out
    }
}

/// What `#[arg(…)]` may hold: each word a method.
#[doc(hidden)]
impl Arg {
    #[must_use]
    pub fn long(mut self, name: impl Into<Option<&'static str>>) -> Self {
        self.long = Some(name.into().map_or_else(|| kebab(self.id), str::to_owned));
        self
    }

    #[must_use]
    pub fn short(mut self, name: char) -> Self {
        self.short = Some(name);
        self
    }

    #[must_use]
    pub fn env(mut self, name: &'static str) -> Self {
        self.env = Some(name);
        self
    }

    #[must_use]
    pub fn default(mut self, value: &'static str) -> Self {
        self.default = Some(value);
        self
    }

    #[must_use]
    pub fn values(mut self, values: &'static [&'static str]) -> Self {
        self.values = Some(values);
        self
    }

    #[must_use]
    pub fn range(mut self, range: impl RangeBounds<i128>) -> Self {
        let from = match range.start_bound() {
            Bound::Included(from) => Some(*from),
            Bound::Excluded(before) => Some(before + 1),
            Bound::Unbounded => None,
        };
        let to = match range.end_bound() {
            Bound::Included(to) => Some(*to),
            Bound::Excluded(after) => Some(after - 1),
            Bound::Unbounded => None,
        };
        self.range = Some((from, to));
        self
    }

    #[must_use]
    pub fn requires(mut self, id: &'static str) -> Self {
        self.requires.push(id);
        self
    }

    #[must_use]
    pub fn conflicts(mut self, id: &'static str) -> Self {
        self.conflicts.push(id);
        self
    }

    #[must_use]
    pub fn overrides(mut self, id: &'static str) -> Self {
        self.overrides.push(id);
        self
    }

    #[must_use]
    pub fn required_unless(mut self, id: &'static str) -> Self {
        self.required_unless.push(id);
        self
    }

    #[must_use]
    pub fn equals(mut self) -> Self {
        self.equals = true;
        self
    }

    #[must_use]
    pub fn negative(mut self) -> Self {
        self.negative = true;
        self
    }

    #[must_use]
    pub fn trailing(mut self) -> Self {
        self.trailing = true;
        self
    }

    #[must_use]
    pub fn value_name(mut self, name: &'static str) -> Self {
        self.value_name = Some(name);
        self
    }

    #[must_use]
    pub fn hide(mut self) -> Self {
        self.hidden = true;
        self
    }

    #[must_use]
    pub fn delimiter(mut self, delimiter: char) -> Self {
        self.delimiter = Some(delimiter);
        self
    }

    #[must_use]
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    #[must_use]
    pub fn set(mut self) -> Self {
        self.set = true;
        self
    }

    #[must_use]
    pub fn global(mut self) -> Self {
        self.global = true;
        self
    }

    #[must_use]
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }
}

/// What was given, by the ids of the arguments.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct Matches {
    values: BTreeMap<&'static str, Vec<OsString>>,
    subcommand: Option<(String, Box<Matches>)>,
}

impl Matches {
    /// The subcommand's variant, if it is `variant`.
    pub fn is(&self, variant: &str) -> Option<&Matches> {
        self.subcommand.as_ref().filter(|(name, _)| *name == kebab(variant)).map(|(_, matches)| &**matches)
    }

    fn get(&self, id: &str) -> &[OsString] {
        self.values.get(id).map_or(&[], Vec::as_slice)
    }
}

fn value<T: FromStr<Err: Display> + 'static>(raw: &OsStr) -> Result<T, String> {
    if TypeId::of::<T>() == TypeId::of::<PathBuf>() {
        if raw.is_empty() {
            return Err("an empty path".into());
        }
        let path: Box<dyn Any> = Box::new(PathBuf::from(raw));
        return Ok(*path.downcast::<T>().expect("the same type"));
    }
    raw.to_str().ok_or("not UTF-8")?.parse().map_err(|error: T::Err| error.to_string())
}

fn check<T: FromStr<Err: Display> + 'static>(raw: &OsStr) -> Result<(), String> {
    value::<T>(raw).map(drop)
}

/// The type of a field: which of [`One`], [`Optional`], [`Valued`] and [`Many`] applies says what the argument is.
#[doc(hidden)]
#[derive(Debug)]
pub struct Of<T>(PhantomData<T>);

impl<T> Of<T> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self(PhantomData)
    }
}

#[doc(hidden)]
pub trait One<T> {
    fn describe(self, arg: Arg) -> Arg;
    fn read(self, matches: &Matches, id: &str) -> Result<T, String>;
}

impl<T: FromStr<Err: Display> + 'static> One<T> for Of<T> {
    fn describe(self, mut arg: Arg) -> Arg {
        arg.check = check::<T>;
        arg.switch = TypeId::of::<T>() == TypeId::of::<bool>() && !arg.set;
        arg.required = !arg.switch && arg.default.is_none();
        arg
    }

    fn read(self, matches: &Matches, id: &str) -> Result<T, String> {
        match matches.get(id).first() {
            Some(raw) => value(raw),
            // Only a switch may be missing here.
            None => value(OsStr::new("false")),
        }
    }
}

#[doc(hidden)]
pub trait Optional<T> {
    fn describe(self, arg: Arg) -> Arg;
    fn read(self, matches: &Matches, id: &str) -> Result<Option<T>, String>;
}

impl<T: FromStr<Err: Display> + 'static> Optional<T> for Of<Option<T>> {
    fn describe(self, mut arg: Arg) -> Arg {
        arg.check = check::<T>;
        arg
    }

    fn read(self, matches: &Matches, id: &str) -> Result<Option<T>, String> {
        matches.get(id).first().map(|raw| value(raw)).transpose()
    }
}

/// An option whose value may be left out.
#[doc(hidden)]
pub trait Valued<T> {
    fn describe(self, arg: Arg) -> Arg;
    fn read(self, matches: &Matches, id: &str) -> Result<Option<Option<T>>, String>;
}

impl<T: FromStr<Err: Display> + 'static> Valued<T> for Of<Option<Option<T>>> {
    fn describe(self, mut arg: Arg) -> Arg {
        arg.check = check::<T>;
        arg.optional_value = true;
        arg
    }

    fn read(self, matches: &Matches, id: &str) -> Result<Option<Option<T>>, String> {
        matches.values.get(id).map(|given| given.first().map(|raw| value(raw)).transpose()).transpose()
    }
}

#[doc(hidden)]
pub trait Many<T> {
    fn describe(self, arg: Arg) -> Arg;
    fn read(self, matches: &Matches, id: &str) -> Result<Vec<T>, String>;
}

impl<T: FromStr<Err: Display> + 'static> Many<T> for Of<Vec<T>> {
    fn describe(self, mut arg: Arg) -> Arg {
        arg.check = check::<T>;
        arg.repeated = true;
        arg
    }

    fn read(self, matches: &Matches, id: &str) -> Result<Vec<T>, String> {
        matches.get(id).iter().map(|raw| value(raw)).collect()
    }
}

struct Reader<'a> {
    /// The program's, as help shows it: it may have a space (`program part`).
    name: &'a str,
    version: &'a str,
    arguments: &'a mut dyn Iterator<Item = OsString>,
    environment: &'a dyn Fn(&str) -> Option<OsString>,
    /// An argument looked at and not taken.
    back: Option<OsString>,
    /// Values of a command's global options given after a subcommand of it.
    globals: Vec<(&'static str, Option<OsString>)>,
}

/// The rest of an argument from the byte `at`, which follows an ASCII character.
#[cfg(unix)]
fn rest(raw: &OsStr, at: usize) -> Option<OsString> {
    use std::os::unix::ffi::OsStrExt;
    Some(OsStr::from_bytes(&raw.as_bytes()[at..]).to_owned())
}

#[cfg(not(unix))]
fn rest(raw: &OsStr, at: usize) -> Option<OsString> {
    raw.to_str().map(|text| text[at..].into())
}

fn is_option(raw: &OsStr) -> bool {
    raw.as_encoded_bytes().starts_with(b"-") && raw != "-"
}

fn is_number(raw: &OsStr) -> bool {
    raw.to_str().and_then(|text| text.strip_prefix('-')).is_some_and(|text| {
        // `parse` would take `-inf` and `-nan`.
        text.starts_with(|c: char| c.is_ascii_digit() || c == '.') && text.parse::<f64>().is_ok()
    })
}

/// The name closest to what was typed, if it is close.
fn closest<'a>(typed: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let allowed = (typed.chars().count() / 3).clamp(1, 3);
    names
        .map(|name| (distance(typed, name), name))
        .filter(|(distance, name)| *distance <= allowed || (typed.len() > 2 && name.starts_with(typed)))
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, name)| name)
}

/// Insertions, deletions, replacements and swaps of neighbours between two words.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            rows[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let mut best = (rows[i - 1][j] + 1)
                    .min(rows[i][j - 1] + 1)
                    .min(rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    best = best.min(rows[i - 2][j - 2] + 1);
                }
                best
            };
        }
    }
    rows[a.len()][b.len()]
}

impl Reader<'_> {
    fn next(&mut self) -> Option<OsString> {
        self.back.take().or_else(|| self.arguments.next())
    }

    /// Reads the arguments of one command, and of the subcommand they lead to.
    fn command(&mut self, command: &Command, path: &str, globals: &[Arg]) -> Result<Matches, Stop> {
        let root = path == self.name;
        let error = |message: &str| command.wrong(path, message);
        let help = |why, code| Stop { why, text: command.help(path, globals, root), code };
        let mut matches = Matches::default();
        let mut positional = command.args.iter().filter(|a| a.is_positional()).peekable();
        let (mut raw_only, mut count) = (false, 0);
        while let Some(raw) = self.next() {
            if !raw_only && raw == "--" {
                raw_only = true;
                continue;
            }
            let value = |arg: &Arg| arg.takes(&raw) || (arg.trailing && !is_known(command, globals, &raw));
            if raw_only || !is_option(&raw) || positional.peek().is_some_and(|arg| value(arg)) {
                // What is no subcommand may be the command's own argument, if it does without one.
                let named = || raw == "help" || command.subcommand(&raw.to_string_lossy()).is_some();
                let own = command.subcommand_optional && (count > 0 || (positional.peek().is_some() && !named()));
                if !command.subcommands.is_empty() && !own {
                    let name = raw.to_string_lossy();
                    if name == "help" {
                        return Err(self.help_of(command, path, globals, root));
                    }
                    let Some(found) = command.subcommand(&name) else {
                        let names = command.subcommands.iter().filter(|c| !c.hidden).map(|c| c.name.as_str());
                        let hint = closest(&name, names)
                            .map(|name| format!("\n\n  tip: a similar command exists: '{name}'"))
                            .unwrap_or_default();
                        return Err(error(&format!("unrecognized subcommand '{name}'{hint}")));
                    };
                    let below = command.globals(globals);
                    let path = format!("{path} {}", found.name);
                    let inner = self.command(found, &path, &below)?;
                    let own = |arg: &&Arg| !arg.global && matches.values.contains_key(arg.id);
                    if let Some(arg) = command.args.iter().find(own).filter(|_| command.subcommand_alone) {
                        let message = format!("'{}' cannot be used with the subcommand '{}'", arg.label(), found.name);
                        return Err(error(&message));
                    }
                    matches.subcommand = Some((found.id.clone(), Box::new(inner)));
                    break;
                }
                count += 1;
                let Some(arg) = positional.peek().copied() else {
                    let takes = match command.args.iter().filter(|a| a.is_positional()).count() {
                        0 => "takes none".to_owned(),
                        1 => "takes one".to_owned(),
                        n => format!("takes {n}"),
                    };
                    return Err(error(&format!("unexpected argument number {count}: the command {takes}")));
                };
                if !arg.repeated {
                    positional.next();
                }
                raw_only |= arg.trailing;
                add(&mut matches, arg, raw);
                continue;
            }
            self.option(command, path, globals, &raw, &mut matches, &help)?;
        }
        if !command.subcommands.is_empty() && !command.subcommand_optional && matches.subcommand.is_none() {
            return Err(help(Why::NoSubcommand, 2));
        }
        for (id, value) in std::mem::take(&mut self.globals) {
            if command.args.iter().any(|arg| arg.global && arg.id == id) {
                matches.values.insert(id, Vec::from_iter(value));
            } else {
                self.globals.push((id, value));
            }
        }
        self.complete(command, &mut matches).map_err(|message| error(&message))?;
        Ok(matches)
    }

    /// `help [COMMAND]…`
    fn help_of(&mut self, command: &Command, path: &str, globals: &[Arg], root: bool) -> Stop {
        let (mut at, mut path, mut globals) = (command, path.to_owned(), globals.to_vec());
        for name in &mut *self.arguments {
            let Some(found) = at.subcommand(&name.to_string_lossy()) else {
                return at.wrong(&path, &format!("unrecognized subcommand '{}'", name.to_string_lossy()));
            };
            let _ = write!(path, " {}", found.name);
            globals = at.globals(&globals);
            at = found;
        }
        let top = std::ptr::eq(at, command);
        Stop { why: Why::Asked, text: at.help(&path, &globals, root && top), code: 0 }
    }

    /// One argument that begins with `-`: a long option, or short ones.
    fn option(
        &mut self,
        command: &Command,
        path: &str,
        globals: &[Arg],
        raw: &OsStr,
        matches: &mut Matches,
        help: &dyn Fn(Why, u8) -> Stop,
    ) -> Result<(), Stop> {
        let error = |message: &str| command.wrong(path, message);
        let known = || command.args.iter().chain(globals).filter(|a| !a.is_positional());
        let root = path == self.name;
        let bytes = raw.as_encoded_bytes();
        // Names are ASCII; what follows them is the value, in whatever bytes.
        if bytes.starts_with(b"--") {
            let end = bytes.iter().position(|b| *b == b'=').unwrap_or(bytes.len());
            let name = String::from_utf8_lossy(&bytes[2..end]).into_owned();
            let inline = (end < bytes.len())
                .then(|| rest(raw, end + 1).ok_or_else(|| error(&format!("the value of '--{name}' is not UTF-8"))))
                .transpose()?;
            if name == "help" {
                return Err(help(Why::Asked, 0));
            }
            if name == "version" && root {
                return Err(self.version(path));
            }
            let Some(arg) = known().find(|a| a.long.as_deref() == Some(&name)) else {
                let hint = closest(&name, known().filter(|a| !a.hidden).filter_map(|a| a.long.as_deref()))
                    .map(|name| format!("\n\n  tip: a similar option exists: '--{name}'"))
                    .unwrap_or_default();
                return Err(error(&format!("unexpected option '--{name}'{hint}")));
            };
            return self.take(command, arg, inline, globals, matches).map_err(|message| error(&message));
        }
        let mut at = 1;
        while at < bytes.len() {
            let letter = char::from(bytes[at]);
            at += 1;
            if letter == 'h' {
                return Err(help(Why::Asked, 0));
            }
            if letter == 'V' && root {
                return Err(self.version(path));
            }
            let Some(arg) = known().find(|a| a.short == Some(letter)) else {
                // Not the letter alone when it is none: it may be the start of a password.
                let what = if letter.is_ascii_alphabetic() { format!(" '-{letter}'") } else { String::new() };
                return Err(error(&format!("unexpected option{what}")));
            };
            if arg.switch {
                self.take(command, arg, None, globals, matches).map_err(|message| error(&message))?;
                continue;
            }
            let from = if bytes.get(at) == Some(&b'=') { at + 1 } else { at };
            let inline = (at < bytes.len())
                .then(|| rest(raw, from).ok_or_else(|| error(&format!("the value of '-{letter}' is not UTF-8"))))
                .transpose()?;
            return self.take(command, arg, inline, globals, matches).map_err(|message| error(&message));
        }
        Ok(())
    }

    fn version(&self, path: &str) -> Stop {
        Stop { why: Why::Asked, text: format!("{path} {}\n", self.version), code: 0 }
    }

    /// Takes an option's value: what followed `=`, or the next argument.
    fn take(
        &mut self,
        command: &Command,
        arg: &Arg,
        inline: Option<OsString>,
        globals: &[Arg],
        matches: &mut Matches,
    ) -> Result<(), String> {
        let label = arg.label();
        let name = label.split([' ', '=', '[']).next().unwrap_or_default();
        let raw = match (arg.switch, inline) {
            (true, Some(_)) => return Err(format!("'{label}' takes no value")),
            (true, None) => Some("true".into()),
            (false, Some(raw)) => Some(raw),
            (false, None) if arg.equals && arg.optional_value => None,
            (false, None) if arg.equals => {
                return Err(format!("a value is required for '{label}'; write it as '{name}=…'"));
            }
            (false, None) => match self.next() {
                Some(raw) if !is_option(&raw) || arg.takes(&raw) => Some(raw),
                following if arg.optional_value => {
                    self.back = following;
                    None
                }
                Some(_) => {
                    return Err(format!(
                        "a value is required for '{label}'; write one that begins with '-' as '{name}=…'"
                    ));
                }
                None => return Err(format!("a value is required for '{label}'")),
            },
        };
        let own = command.args.iter().any(|own| own.id == arg.id);
        if !own && globals.iter().any(|global| global.id == arg.id) {
            self.globals.push((arg.id, raw));
            return Ok(());
        }
        for other in command.args.iter().filter(|other| overrides(arg, other)) {
            matches.values.remove(other.id);
        }
        if !arg.repeated && matches.values.contains_key(arg.id) {
            return Err(format!("'{label}' cannot be used multiple times"));
        }
        match raw {
            Some(raw) => add(matches, arg, raw),
            None => drop(matches.values.entry(arg.id).or_default()),
        }
        Ok(())
    }

    /// Fills in the environment and the defaults, and checks what belongs together and every value.
    fn complete(&self, command: &Command, matches: &mut Matches) -> Result<(), String> {
        let typed: Vec<&Arg> = command.args.iter().filter(|arg| matches.values.contains_key(arg.id)).collect();
        for arg in &command.args {
            // An option that takes its place was given, or it was.
            if typed.iter().any(|given| given.id == arg.id || overrides(given, arg)) {
                continue;
            }
            if let Some(name) = arg.env
                && let Some(raw) = (self.environment)(name).filter(|raw| !raw.is_empty())
            {
                add(matches, arg, raw);
            }
        }
        let given = |id: &str| matches.values.contains_key(id);
        // Its own arguments are for when no subcommand is given.
        let aside = command.subcommand_alone && matches.subcommand.is_some();
        let mut missing: Vec<String> = Vec::new();
        for arg in &command.args {
            if !given(arg.id) {
                let unless = &arg.required_unless;
                if arg.required || (!aside && !unless.is_empty() && !unless.iter().any(|id| given(id))) {
                    missing.push(arg.label());
                }
                continue;
            }
            if let Some(other) = arg.conflicts.iter().find(|id| given(id)) {
                return Err(format!("'{}' cannot be used with '{}'", arg.label(), command.find(other).label()));
            }
            for other in arg.requires.iter().filter(|id| !given(id)).map(|id| command.find(id).label()) {
                if !missing.contains(&other) {
                    missing.push(other);
                }
            }
        }
        for group in &command.one_of {
            let labels = |ids: &mut dyn Iterator<Item = &&'static str>| {
                ids.map(|id| command.find(id).label()).collect::<Vec<_>>()
            };
            match group.iter().filter(|id| given(id)).count() {
                0 if aside => {}
                0 => missing.push(format!("<{}>", labels(&mut group.iter()).join("|"))),
                1 => {}
                _ => {
                    let labels = labels(&mut group.iter().filter(|id| given(id)));
                    return Err(format!("'{}' cannot be used with '{}'", labels[0], labels[1]));
                }
            }
        }
        if !missing.is_empty() {
            return Err(format!("the following required arguments were not provided:\n  {}", missing.join("\n  ")));
        }
        for arg in &command.args {
            if let Some(default) = arg.default.filter(|_| !matches.values.contains_key(arg.id)) {
                add(matches, arg, default.into());
            }
            for raw in matches.get(arg.id) {
                let allowed = arg.values.is_none_or(|values| values.iter().any(|value| raw == *value));
                let result = if allowed {
                    (arg.check)(raw).and_then(|()| arg.in_range(raw))
                } else {
                    Err(format!("one of: {}", arg.values.unwrap_or_default().join(", ")))
                };
                if let Err(reason) = result {
                    // The reason may repeat the value.
                    return Err(if arg.secret {
                        format!("invalid value for '{}'", arg.label())
                    } else {
                        format!("invalid value '{}' for '{}': {reason}", raw.to_string_lossy(), arg.label())
                    });
                }
            }
        }
        Ok(())
    }
}

/// Whether, of two options, the last given counts alone.
fn overrides(one: &Arg, other: &Arg) -> bool {
    one.overrides.contains(&other.id) || other.overrides.contains(&one.id)
}

/// Whether `raw`, which begins with `-`, is an option the command has.
fn is_known(command: &Command, globals: &[Arg], raw: &OsStr) -> bool {
    let text = raw.to_string_lossy();
    let known = |test: &dyn Fn(&Arg) -> bool| command.args.iter().chain(globals).any(test);
    match text.strip_prefix("--") {
        Some(long) => {
            let name = long.split('=').next().unwrap_or_default();
            name == "help" || known(&|arg| arg.long.as_deref() == Some(name))
        }
        None => text.chars().nth(1).is_some_and(|c| c == 'h' || known(&|arg| arg.short == Some(c))),
    }
}

fn add(matches: &mut Matches, arg: &Arg, raw: OsString) {
    let values = matches.values.entry(arg.id).or_default();
    match (arg.delimiter, raw.to_str()) {
        (Some(delimiter), Some(text)) => values.extend(text.split(delimiter).map(OsString::from)),
        _ => values.push(raw),
    }
}

/// An enum of the words an argument may be, each written once: it reads them, writes them ([`Display`](std::fmt::Display))
/// and lists them for `#[arg(values = …)]`.
///
/// ```
/// kernoid_runtime::choices! {
///     /// How much is kept in memory.
///     #[derive(Debug, Clone, Copy, PartialEq)]
///     pub enum Memory {
///         Disk = "disk",
///         /// Everything.
///         Full = "full",
///     }
/// }
///
/// kernoid_runtime::commands! {
///     struct Program {
///         #[arg(long, default = "disk", values = Memory::VALUES)]
///         memory: Memory,
///     }
/// }
///
/// let read = |arguments: &[&str]| kernoid_runtime::cli::read::<Program>("p", "1", arguments, |_| None);
/// assert_eq!(read(&["--memory=full"]).unwrap().memory, Memory::Full);
/// assert!(read(&["--memory=none"]).unwrap_err().text.contains("one of: disk, full"));
/// ```
#[macro_export]
macro_rules! choices {
    (
        $(#[$about:meta])*
        $vis:vis enum $name:ident { $( $(#[$help:meta])* $variant:ident = $word:literal ),* $(,)? }
    ) => {
        $(#[$about])*
        $vis enum $name { $( $(#[$help])* $variant ),* }

        impl $name {
            /// The words, in the order of the variants.
            $vis const VALUES: &'static [&'static str] = &[$($word),*];

            /// The word of a variant.
            $vis const fn word(&self) -> &'static str {
                match self { $( Self::$variant => $word ),* }
            }
        }

        impl ::std::str::FromStr for $name {
            type Err = ::std::string::String;

            fn from_str(text: &str) -> ::std::result::Result<Self, ::std::string::String> {
                match text {
                    $( $word => ::std::result::Result::Ok(Self::$variant), )*
                    _ => ::std::result::Result::Err(::std::format!("one of: {}", Self::VALUES.join(", "))),
                }
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(self.word())
            }
        }
    };
}

/// Describes a program's arguments as a struct, or its subcommands as an enum; see [`cli`](crate::cli).
#[macro_export]
macro_rules! commands {
    (
        $(#[doc = $about:expr])*
        $(#[one_of($($one:ident),+ $(,)?)])?
        $vis:vis struct $name:ident {
            $(
                $(#[doc = $help:expr])*
                $(#[cfg($($cfg:tt)*)])?
                $(#[arg($($arg:tt)*)])?
                $fvis:vis $field:ident: $ty:ty
            ),* $(,)?
        }
    ) => {
        $(#[doc = $about])*
        #[derive(Debug)]
        $vis struct $name { $( $(#[doc = $help])* $(#[cfg($($cfg)*)])? $fvis $field: $ty, )* }

        impl $crate::cli::Arguments for $name {
            const ABOUT: &'static [&'static str] = &[$($about),*];
            fn describe(command: $crate::cli::Command) -> $crate::cli::Command {
                $(
                    $(#[cfg($($cfg)*)])?
                    let command = $crate::commands!(@describe command ($($($arg)*)?) $field ($ty) [$($help),*]);
                )*
                $( let command = command.one_of(&[$(stringify!($one)),+]); )?
                command
            }
            fn read(matches: &$crate::cli::Matches) -> ::std::result::Result<Self, ::std::string::String> {
                Ok(Self { $(
                    $(#[cfg($($cfg)*)])?
                    $field: $crate::commands!(@read matches ($($($arg)*)?) $field ($ty)),
                )* })
            }
        }
    };
    (
        $(#[doc = $about:expr])*
        $vis:vis enum $name:ident {
            $(
                $(#[doc = $command:expr])*
                $(#[cfg($($on:tt)*)])?
                $(#[command($($key:ident $(= $value:expr)?),* $(,)?)])?
                $variant:ident
                $( ( $sub:ty ) )?
                $( {
                    $(
                        $(#[doc = $help:expr])*
                        $(#[cfg($($cfg:tt)*)])?
                        $(#[arg($($arg:tt)*)])?
                        $field:ident: $ty:ty
                    ),* $(,)?
                } )?
            ),* $(,)?
        }
    ) => {
        $(#[doc = $about])*
        #[derive(Debug)]
        $vis enum $name { $(
            $(#[doc = $command])*
            $(#[cfg($($on)*)])?
            $variant $( ($sub) )? $( { $( $(#[doc = $help])* $(#[cfg($($cfg)*)])? $field: $ty ),* } )?
        ),* }

        impl $crate::cli::Subcommands for $name {
            fn describe() -> ::std::vec::Vec<$crate::cli::Command> {
                let mut all = ::std::vec::Vec::new();
                $(
                    $(#[cfg($($on)*)])?
                    {
                        let command = $crate::cli::Command::new(stringify!($variant), &[$($command),*]);
                        $( $( let command = command.$key($($value)?); )* )?
                        $( let command = command
                            .subcommands(<$sub as $crate::cli::Subcommands>::describe())
                            .optional(<$sub as $crate::cli::Subcommands>::OPTIONAL); )?
                        $( $(
                            $(#[cfg($($cfg)*)])?
                            let command =
                                $crate::commands!(@describe command ($($($arg)*)?) $field ($ty) [$($help),*]);
                        )* )?
                        all.push(command);
                    }
                )*
                all
            }
            fn read(matches: &$crate::cli::Matches) -> ::std::result::Result<Self, ::std::string::String> {
                $(
                    $(#[cfg($($on)*)])?
                    {
                        if let Some(_matches) = matches.is(stringify!($variant)) {
                            return Ok(Self::$variant
                                $( (<$sub as $crate::cli::Subcommands>::read(_matches)?) )?
                                $( { $(
                                    $(#[cfg($($cfg)*)])?
                                    $field: $crate::commands!(@read _matches ($($($arg)*)?) $field ($ty)),
                                )* } )?
                            );
                        }
                    }
                )*
                Err("no command".into())
            }
        }
    };

    (@describe $command:ident (command) $field:ident ($ty:ty) $help:tt) => {
        $command
            .subcommands(<$ty as $crate::cli::Subcommands>::describe())
            .optional(<$ty as $crate::cli::Subcommands>::OPTIONAL)
    };
    (@describe $command:ident (command, alone) $field:ident ($ty:ty) $help:tt) => {
        $crate::commands!(@describe $command (command) $field ($ty) $help).alone(true)
    };
    (@describe $command:ident (flatten) $field:ident ($ty:ty) $help:tt) => {
        <$ty as $crate::cli::Arguments>::describe($command)
    };
    (@describe $command:ident ($($key:ident $(= $value:expr)?),* $(,)?) $field:ident ($ty:ty) [$($help:expr),*]) => {{
        #[allow(unused_imports)]
        use $crate::cli::{Many as _, One as _, Optional as _, Valued as _};
        let arg = $crate::cli::Arg::new(stringify!($field), &[$($help),*]);
        $( let arg = $crate::commands!(@set arg $key $($value)?); )*
        $command.arg($crate::cli::Of::<$ty>::new().describe(arg))
    }};
    (@set $arg:ident long) => { $arg.long(None) };
    (@set $arg:ident $key:ident $($value:expr)?) => { $arg.$key($($value)?) };

    (@read $matches:ident (command) $field:ident ($ty:ty)) => {
        <$ty as $crate::cli::Subcommands>::read($matches)?
    };
    (@read $matches:ident (command, alone) $field:ident ($ty:ty)) => {
        <$ty as $crate::cli::Subcommands>::read($matches)?
    };
    (@read $matches:ident (flatten) $field:ident ($ty:ty)) => {
        <$ty as $crate::cli::Arguments>::read($matches)?
    };
    (@read $matches:ident ($($arg:tt)*) $field:ident ($ty:ty)) => {{
        #[allow(unused_imports)]
        use $crate::cli::{Many as _, One as _, Optional as _, Valued as _};
        $crate::cli::Of::<$ty>::new().read($matches, stringify!($field))?
    }};
}
