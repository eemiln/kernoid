// SPDX-License-Identifier: MIT
//! Arguments of a program as `commands!` describes them: what is read, what is refused, what help says.

use std::{ffi::OsString, path::PathBuf};

use kernoid_runtime::cli::{self, Stop, Why};

kernoid_runtime::commands! {
    /// Tends a garden.
    ///
    /// Everything about plants.
    pub struct Garden {
        /// The settings file.
        #[arg(long, short = 'c', env = "GARDEN_CONFIG", global)]
        config: Option<PathBuf>,
        #[arg(command)]
        command: Command,
    }
}

kernoid_runtime::commands! {
    pub enum Command {
        /// Water everything.
        Water,
        /// Plant something.
        Plant {
            /// What to plant.
            name: String,
            #[arg(long, default = "1")]
            count: u8,
            #[arg(long = "label")]
            labels: Vec<String>,
            #[arg(long, short = 'd')]
            deep: bool,
            #[arg(long, short = 'q')]
            quick: bool,
            #[arg(long, requires = "bed")]
            row: Option<u32>,
            #[arg(long, conflicts = "pot")]
            bed: Option<String>,
            #[arg(long)]
            pot: Option<String>,
        },
        /// Who may come in.
        Gate(GateCommand),
        ReadSign { file: PathBuf, more: Vec<PathBuf> },
        SetLight {
            #[arg(long, set)]
            on: bool,
            #[arg(long, set, default = "true")]
            warm: bool,
            #[arg(long, values = &["red", "green"], delimiter = ',')]
            colours: Vec<String>,
        },
    }
}

kernoid_runtime::commands! {
    /// Nested.
    pub enum GateCommand {
        /// Let someone in.
        Open {
            #[arg(flatten)]
            who: Who,
            #[arg(long = "reason", required)]
            reasons: Vec<String>,
        },
        Code {
            #[arg(long, secret, env = "GARDEN_CODE")]
            code: u32,
        },
    }
}

kernoid_runtime::commands! {
    #[one_of(person, group)]
    pub struct Who {
        #[arg(long)]
        person: Option<u32>,
        #[arg(long)]
        group: Option<u32>,
    }
}

fn with(env: &[(&str, &str)], args: &[&str]) -> Result<Garden, Stop> {
    cli::read("garden", "1.2.3", args, |name| {
        env.iter().find(|(known, _)| *known == name).map(|(_, value)| OsString::from(value))
    })
}

fn read(args: &[&str]) -> Garden {
    with(&[], args).unwrap_or_else(|stop| panic!("{args:?}: {}", stop.text))
}

fn refused(args: &[&str]) -> String {
    let stop = with(&[], args).expect_err(&format!("{args:?} is refused"));
    assert_eq!(stop.code, 2, "{args:?}: {}", stop.text);
    stop.text
}

fn debug(args: &[&str]) -> String {
    format!("{:?}", read(args).command)
}

#[test]
fn options_and_positionals_in_any_order() {
    let expected = "Plant { name: \"rose\", count: 3, labels: [\"a\", \"b\"], deep: true, quick: true, row: None, \
                    bed: None, pot: None }";
    for args in [
        &["plant", "rose", "--count", "3", "--label", "a", "--label=b", "-dq"][..],
        &["plant", "--count=3", "--label=a", "--label", "b", "-q", "--deep", "rose"],
        &["plant", "--count=3", "--label=a", "--label=b", "-qd", "--", "rose"],
    ] {
        assert_eq!(debug(args), expected);
    }
}

#[test]
fn values_that_look_like_options() {
    assert!(debug(&["plant", "--", "--rose"]).contains("name: \"--rose\""));
    assert!(debug(&["plant", "-"]).contains("name: \"-\""));
    assert!(debug(&["plant", "x", "--pot=-5"]).contains("pot: Some(\"-5\")"));
    assert!(debug(&["plant", "x", "--pot=a=b"]).contains("pot: Some(\"a=b\")"));
    assert!(debug(&["plant", "x", "--pot="]).contains("pot: Some(\"\")"));
    assert!(refused(&["plant", "x", "--pot", "-5"]).contains("'--pot=…'"));
    assert!(refused(&["plant", "x", "--pot"]).contains("a value is required for '--pot <POT>'"));
    assert!(refused(&["plant", "x", "--deep=yes"]).contains("'--deep' takes no value"));
}

#[test]
fn the_programs_own_options_work_at_every_level() {
    for args in [
        &["-c", "a.toml", "water"][..],
        &["-ca.toml", "water"],
        &["water", "--config=a.toml"],
        &["gate", "-c=a.toml", "code", "--code", "5"],
        &["gate", "code", "--code", "5", "--config", "a.toml"],
    ] {
        assert_eq!(read(args).config, Some("a.toml".into()), "{args:?}");
    }
    let env = [("GARDEN_CONFIG", "env.toml")];
    assert_eq!(with(&env, &["water"]).unwrap().config, Some("env.toml".into()));
    assert_eq!(with(&env, &["water", "-c", "a.toml"]).unwrap().config, Some("a.toml".into()));
    assert_eq!(with(&[("GARDEN_CONFIG", "")], &["water"]).unwrap().config, None);
}

/// A part of a program with arguments of its own: `yard garden …`.
#[test]
fn a_programs_name_may_have_a_space() {
    let read = |args: &[&str]| cli::read::<Garden>("yard garden", "1.2.3", args.to_vec(), |_| None);
    for args in [["-c", "/x", "water"], ["water", "-c", "/x"]] {
        assert_eq!(read(&args).unwrap().config, Some(PathBuf::from("/x")));
    }
    assert!(read(&["--help"]).unwrap_err().text.contains("yard garden"));
    assert!(read(&["--version"]).unwrap_err().text.contains("1.2.3"));
}

#[test]
fn what_belongs_together() {
    assert!(debug(&["plant", "x", "--row", "2", "--bed", "b"]).contains("row: Some(2)"));
    assert!(refused(&["plant", "x", "--row", "2"]).contains("not provided:\n  --bed <BED>"));
    assert!(
        refused(&["plant", "x", "--pot", "a", "--bed", "b"])
            .contains("'--bed <BED>' cannot be used with '--pot <POT>'")
    );
    assert_eq!(
        debug(&["gate", "open", "--person", "1", "--reason", "r"]),
        "Gate(Open { who: Who { person: Some(1), group: None }, reasons: [\"r\"] })"
    );
    assert!(refused(&["gate", "open", "--reason", "r"]).contains("<--person <PERSON>|--group <GROUP>>"));
    assert!(refused(&["gate", "open", "--person", "1", "--group", "2", "--reason", "r"]).contains("cannot be used"));
    assert!(refused(&["gate", "open", "--person", "1"]).contains("--reason <REASON>"));
    assert!(refused(&["plant"]).contains("not provided:\n  <NAME>"));
    assert!(refused(&["plant", "x", "--count", "1", "--count", "2"]).contains("multiple times"));
    assert!(refused(&["plant", "x", "-dd"]).contains("multiple times"));
}

#[test]
fn values_have_types() {
    assert_eq!(debug(&["set-light", "--on", "false"]), "SetLight { on: false, warm: true, colours: [] }");
    assert_eq!(
        debug(&["set-light", "--on=true", "--warm=false", "--colours", "red,green", "--colours=red"]),
        "SetLight { on: true, warm: false, colours: [\"red\", \"green\", \"red\"] }"
    );
    assert!(refused(&["set-light", "--on"]).contains("a value is required"));
    assert!(refused(&["set-light", "--on", "yes"]).contains("invalid value 'yes' for '--on <ON>'"));
    assert!(refused(&["set-light", "--on", "true", "--colours", "red,blue"]).contains("'blue'"));
    assert!(refused(&["plant", "x", "--count", "300"]).contains("invalid value '300' for '--count <COUNT>'"));
    assert!(refused(&["read-sign", ""]).contains("an empty path"));
    assert_eq!(debug(&["read-sign", "a", "b", "c"]), "ReadSign { file: \"a\", more: [\"b\", \"c\"] }");
}

/// Paths are what the system allows, not only UTF-8; text is UTF-8.
#[cfg(unix)]
#[test]
fn paths_need_not_be_utf_8() {
    use std::os::unix::ffi::OsStringExt;
    let bytes = |text: &[u8]| OsString::from_vec(text.to_vec());
    let read = |args: Vec<OsString>| cli::read::<Garden>("garden", "1", args, |_| None);
    let garden = read(vec![bytes(b"--config=\xff.toml"), "read-sign".into(), bytes(b"a\xfe")]).unwrap();
    assert_eq!(garden.config, Some(bytes(b"\xff.toml").into()));
    assert!(matches!(garden.command, Command::ReadSign { file, .. } if file == bytes(b"a\xfe")));
    let garden = read(vec![bytes(b"-c\xff"), "water".into()]).unwrap();
    assert_eq!(garden.config, Some(bytes(b"\xff").into()));
    assert!(read(vec!["plant".into(), bytes(b"\xff")]).unwrap_err().text.contains("not UTF-8"));
    // Neither panics nor finds an option.
    assert_eq!(read(vec![bytes(b"--\xff=\xfe"), "water".into()]).unwrap_err().code, 2);
    assert_eq!(read(vec![bytes(b"-\xff"), "water".into()]).unwrap_err().code, 2);
}

#[test]
fn errors_help_and_keep_secrets() {
    assert!(refused(&["watr"]).contains("a similar command exists: 'water'"));
    assert!(refused(&["gaet", "open"]).contains("'gate'"));
    assert!(!refused(&["zzz"]).contains("tip"));
    let text = refused(&["plant", "x", "--cuont", "3"]);
    assert!(text.contains("'--count'") && text.contains("Usage: garden plant [OPTIONS] <NAME>"), "{text}");
    // A password in the wrong place is not repeated.
    for args in [
        &["plant", "rose", "hunter2"][..],
        &["plant", "rose", "--pasword=hunter2"],
        &["water", "hunter2"],
        &["gate", "code", "--code", "hunter2"],
    ] {
        let text = refused(args);
        assert!(!text.contains("hunter2"), "{text}");
    }
    let stop = with(&[("GARDEN_CODE", "hunter2")], &["gate", "code"]).unwrap_err();
    assert!(!stop.text.contains("hunter2") && stop.text.contains("--code <CODE>"), "{}", stop.text);
}

#[test]
fn help_and_version() {
    let help = |args: &[&str]| {
        let stop = with(&[("GARDEN_CONFIG", "private")], args).unwrap_err();
        assert_eq!(stop.code, 0, "{}", stop.text);
        stop.text
    };
    let expected = "\
Tends a garden.

Everything about plants.

Usage: garden [OPTIONS] <COMMAND>

Commands:
  water      Water everything.
  plant      Plant something.
  gate       Who may come in.
  read-sign
  set-light
  help       Print the help of a command

Options:
  -c, --config <CONFIG>  The settings file. [env: GARDEN_CONFIG]
  -h, --help             Print help
  -V, --version          Print the version
";
    assert_eq!(help(&["--help"]), expected);
    assert_eq!(help(&["help"]), expected);
    let plant = help(&["plant", "-h"]);
    assert_eq!(plant, help(&["help", "plant"]));
    assert!(plant.contains("Usage: garden plant [OPTIONS] <NAME>\n"), "{plant}");
    assert!(plant.contains("  <NAME>  What to plant.\n") && plant.contains("[default: 1]"), "{plant}");
    assert!(plant.contains("-c, --config") && !plant.contains("--version"), "{plant}");
    assert!(!plant.contains("private"));
    let open = help(&["gate", "open", "--help"]);
    assert!(
        open.contains("Usage: garden gate open --reason <REASON>... <--person <PERSON>|--group <GROUP>>"),
        "{open}"
    );
    assert_eq!(help(&["-V"]), "garden 1.2.3\n");
    assert_eq!(help(&["--version"]), "garden 1.2.3\n");
    assert!(refused(&["water", "--version"]).contains("unexpected option"));
    // A program called with nothing shows its help, as an error.
    assert_eq!(refused(&[]), expected);
    assert!(refused(&["gate"]).contains("Usage: garden gate <COMMAND>"));
}

// What command lines written for other parsers need.

kernoid_runtime::commands! {
    /// Drives a crane.
    pub struct Crane {
        #[arg(command)]
        command: Option<CraneCommand>,
        #[arg(long)]
        all: bool,
        load: Option<String>,
    }
}

kernoid_runtime::commands! {
    pub enum CraneCommand {
        /// Move the hook.
        Move {
            #[arg(negative)]
            x: f64,
            #[arg(negative, value_name = "height")]
            y: Option<f64>,
            #[arg(long, negative)]
            turn: Option<i32>,
        },
        /// Take something down.
        #[command(name = "rm", alias = "del", alias = "drop")]
        Remove {
            #[arg(long, short = 'w')]
            wait: Option<Option<u32>>,
            #[arg(long, equals, value_name = "path")]
            socket: Option<Option<PathBuf>>,
            #[arg(long, equals)]
            exact: Option<u8>,
            what: Vec<String>,
        },
        /// Run a command.
        Run {
            #[arg(long, short = 'v')]
            verbose: bool,
            place: String,
            #[arg(trailing)]
            line: Vec<OsString>,
        },
        Light {
            #[arg(long, overrides = "no_beam", env = "CRANE_BEAM")]
            beam: bool,
            #[arg(long)]
            no_beam: bool,
            #[arg(long, overrides = "colour")]
            colour: Option<String>,
        },
        Weigh {
            #[arg(long, required_unless = "list")]
            kilos: Option<u32>,
            #[arg(long)]
            list: bool,
            #[arg(long, hide)]
            debugging: bool,
            /// Not on this system.
            #[cfg(any())]
            #[arg(long)]
            never: NoSuchType,
            #[cfg(all())]
            #[arg(long)]
            always: bool,
        },
        #[command(hide)]
        Switchboard,
        #[cfg(any())]
        #[command(hide)]
        Never(NoSuchType),
        /// Its parts.
        Parts(Option<PartsCommand>),
        /// Its crew.
        Crew {
            #[arg(flatten)]
            what: Crew,
        },
        Tower {
            #[arg(long, range = 1..=9)]
            floors: Option<u8>,
            #[arg(long, range = 1.., default = "5")]
            depth: u32,
        },
    }
}

kernoid_runtime::commands! {
    pub enum PartsCommand {
        List,
    }
}

kernoid_runtime::commands! {
    pub struct Crew {
        /// Where it is written.
        #[arg(long, short = 'b', default = "book", env = "CRANE_BOOK", global)]
        book: PathBuf,
        #[arg(command)]
        command: CrewCommand,
    }
}

kernoid_runtime::commands! {
    pub enum CrewCommand {
        List,
        Add { name: String },
    }
}

fn crane(env: &[(&str, &str)], args: &[&str]) -> Result<String, String> {
    let read = cli::read::<Crane>("crane", "1", args, |name| {
        env.iter().find(|(known, _)| *known == name).map(|(_, value)| OsString::from(value))
    });
    match read {
        Ok(Crane { command: Some(command), all: false, load: None }) => Ok(format!("{command:?}")),
        Ok(crane) => Ok(format!("{crane:?}")),
        Err(stop) => Err(stop.text),
    }
}

fn moved(args: &[&str]) -> String {
    crane(&[], args).unwrap_or_else(|text| panic!("{args:?}: {text}"))
}

#[test]
fn a_subcommand_may_be_left_out() {
    assert_eq!(moved(&[]), "Crane { command: None, all: false, load: None }");
    assert_eq!(moved(&["--all"]), "Crane { command: None, all: true, load: None }");
    assert_eq!(moved(&["beam", "--all"]), "Crane { command: None, all: true, load: Some(\"beam\") }");
    // After an argument of its own there is none.
    assert!(crane(&[], &["beam", "rm"]).unwrap_err().contains("unexpected argument number 2"));
    assert_eq!(moved(&["parts"]), "Parts(None)");
    assert_eq!(moved(&["parts", "list"]), "Parts(Some(List))");
    assert!(crane(&[], &["parts", "lits"]).unwrap_err().contains("'list'"));
    assert!(crane(&[], &["parts", "-h"]).unwrap_err().contains("Usage: crane parts [COMMAND]"));
}

#[test]
fn negative_numbers() {
    assert_eq!(moved(&["move", "-13.4", "-.5"]), "Move { x: -13.4, y: Some(-0.5), turn: None }");
    assert_eq!(moved(&["move", "--turn", "-90", "2"]), "Move { x: 2.0, y: None, turn: Some(-90) }");
    assert!(crane(&[], &["move", "-inf"]).unwrap_err().contains("unexpected option"));
    assert!(crane(&[], &["move", "-1x"]).unwrap_err().contains("unexpected option"));
    assert!(crane(&[], &["run", "-5"]).unwrap_err().contains("unexpected option"));
}

#[test]
fn a_value_may_be_left_out() {
    let wait = |args: &[&str]| moved(&[&["rm"], args].concat());
    let rm = |wait: &str, socket: &str, what: &str| {
        format!("Remove {{ wait: {wait}, socket: {socket}, exact: None, what: {what} }}")
    };
    assert_eq!(wait(&[]), rm("None", "None", "[]"));
    assert_eq!(wait(&["--wait"]), rm("Some(None)", "None", "[]"));
    for args in [&["--wait", "600"][..], &["--wait=600"], &["-w600"], &["-w", "600"]] {
        assert_eq!(wait(args), rm("Some(Some(600))", "None", "[]"));
    }
    assert_eq!(wait(&["-w", "--socket", "a"]), rm("Some(None)", "Some(None)", "[\"a\"]"));
    assert_eq!(wait(&["--wait", "--", "5"]), rm("Some(None)", "None", "[\"5\"]"));
    assert_eq!(wait(&["--socket=/run/x"]), rm("None", "Some(Some(\"/run/x\"))", "[]"));
    assert!(crane(&[], &["rm", "--wait", "long"]).unwrap_err().contains("invalid value 'long'"));
    assert!(crane(&[], &["rm", "--exact", "5"]).unwrap_err().contains("write it as '--exact=…'"));
    assert!(moved(&["rm", "--exact=5"]).contains("exact: Some(5)"));
}

#[test]
fn everything_after_the_first_belongs_to_the_command_that_is_run() {
    assert_eq!(moved(&["run", "-v", "a"]), "Run { verbose: true, place: \"a\", line: [] }");
    for args in [&["run", "a", "ls", "-v", "--", "--help"][..], &["run", "a", "--", "ls", "-v", "--", "--help"]] {
        let expected = "Run { verbose: false, place: \"a\", line: [\"ls\", \"-v\", \"--\", \"--help\"] }";
        assert_eq!(moved(args), expected);
    }
    // Before it, the command's own options are its own.
    assert_eq!(moved(&["run", "a", "-v", "-x", "-v"]), "Run { verbose: true, place: \"a\", line: [\"-x\", \"-v\"] }");
}

#[test]
fn the_last_of_two_options_counts() {
    let light = |env: &[(&str, &str)], args: &[&str]| crane(env, &[&["light"], args].concat()).unwrap();
    let expected = |beam, no| format!("Light {{ beam: {beam}, no_beam: {no}, colour: None }}");
    assert_eq!(light(&[], &["--beam", "--no-beam"]), expected(false, true));
    assert_eq!(light(&[], &["--no-beam", "--beam"]), expected(true, false));
    let env = [("CRANE_BEAM", "true")];
    assert_eq!(light(&env, &[]), expected(true, false));
    assert_eq!(light(&env, &["--no-beam"]), expected(false, true));
    assert!(light(&[], &["--colour=red", "--colour=blue"]).contains("colour: Some(\"blue\")"));
    assert!(crane(&[], &["light", "--beam", "--beam"]).unwrap_err().contains("multiple times"));
}

#[test]
fn required_unless_another_is_given() {
    assert!(moved(&["weigh", "--kilos", "5"]).contains("kilos: Some(5)"));
    assert!(moved(&["weigh", "--list"]).contains("kilos: None"));
    assert!(crane(&[], &["weigh"]).unwrap_err().contains("not provided:\n  --kilos <KILOS>"));
}

#[test]
fn names_and_what_help_leaves_out() {
    for name in ["rm", "del", "drop"] {
        assert!(moved(&[name, "x"]).starts_with("Remove"), "{name}");
        assert!(crane(&[], &["help", name]).unwrap_err().contains("Usage: crane rm [OPTIONS] [WHAT]..."));
    }
    let help = crane(&[], &["-h"]).unwrap_err();
    assert!(help.contains("Usage: crane [OPTIONS] [LOAD] [COMMAND]\n"), "{help}");
    assert!(help.contains("\n  rm ") && !help.contains("remove") && !help.contains("switchboard"), "{help}");
    assert_eq!(moved(&["switchboard"]), "Switchboard");
    assert!(!crane(&[], &["weigh", "-h"]).unwrap_err().contains("debugging"));
    assert!(moved(&["weigh", "--list", "--debugging"]).contains("debugging: true"));
    let help = crane(&[], &["rm", "-h"]).unwrap_err();
    assert!(help.contains("  -w, --wait [<WAIT>]") && help.contains("      --socket[=<path>]"), "{help}");
    assert!(help.contains("      --exact=<EXACT>"), "{help}");
    assert!(crane(&[], &["move", "-h"]).unwrap_err().contains("<X> [height]"));
}

#[test]
fn the_outline_says_all_of_it() {
    let outline = cli::program::<Crane>("crane").outline();
    for line in [
        "(program) optional-subcommand",
        "rm alias=del alias=drop",
        "  --wait -w optional-value",
        "  --socket optional-value equals",
        "  <x> required negative",
        "  <line> repeated trailing",
        "  --debugging switch hidden",
        "switchboard hidden",
    ] {
        assert!(outline.lines().any(|l| l == line), "{line}\n{outline}");
    }
}

#[test]
fn a_commands_own_options_work_below_it() {
    let crew = |book: &str| format!("Crew {{ what: Crew {{ book: \"{book}\", command: List }} }}");
    assert_eq!(moved(&["crew", "list"]), crew("book"));
    for args in [&["crew", "--book", "x", "list"][..], &["crew", "list", "--book", "x"], &["crew", "list", "-bx"]] {
        assert_eq!(moved(args), crew("x"), "{args:?}");
    }
    assert_eq!(crane(&[("CRANE_BOOK", "y")], &["crew", "list"]).unwrap(), crew("y"));
    // Not above it, nor beside it.
    assert!(crane(&[], &["--book", "x", "crew", "list"]).unwrap_err().contains("unexpected option '--book'"));
    assert!(crane(&[], &["parts", "--book", "x"]).unwrap_err().contains("unexpected option '--book'"));
    for args in [["crew", "list", "-h"], ["help", "crew", "list"]] {
        let help = crane(&[], &args).unwrap_err();
        assert!(help.contains("-b, --book <BOOK>  Where it is written."), "{help}");
    }
}

#[test]
fn ranges_of_numbers() {
    assert!(moved(&["tower", "--floors", "9"]).contains("floors: Some(9), depth: 5"));
    assert!(crane(&[], &["tower", "--floors", "10"]).unwrap_err().contains("'10' for '--floors <FLOORS>': 1 to 9"));
    assert!(crane(&[], &["tower", "--depth", "0"]).unwrap_err().contains("at least 1"));
    let help = crane(&[], &["tower", "-h"]).unwrap_err();
    assert!(help.contains("[1 to 9]") && help.contains("[at least 1] [default: 5]"), "{help}");
}

#[test]
fn a_program_says_what_its_usage_errors_exit_with() {
    let stop = |args: &[&str]| cli::read::<Crane>("crane", "1", args, |_| None).unwrap_err().with_usage_code(64).code;
    assert_eq!((stop(&["-x"]), stop(&["-h"])), (64, 0));
}

#[test]
fn what_is_left_out_of_the_build() {
    assert!(moved(&["weigh", "--list", "--always"]).contains("always: true"));
    assert!(crane(&[], &["weigh", "--list", "--never"]).unwrap_err().contains("unexpected option '--never'"));
    // No command, so the program's own argument.
    assert!(moved(&["never"]).contains("load: Some(\"never\")"));
}

kernoid_runtime::choices! {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Colour {
        Red = "red",
        DarkBlue = "dark-blue",
    }
}

#[test]
fn choices_are_written_once() {
    assert_eq!(Colour::VALUES, ["red", "dark-blue"]);
    for colour in [Colour::Red, Colour::DarkBlue] {
        assert_eq!(colour.to_string().parse(), Ok(colour));
    }
    assert_eq!("blue".parse::<Colour>(), Err("one of: red, dark-blue".to_owned()));
}

#[test]
fn differences_of_a_program_that_reads_in_its_own_way() {
    let outline = cli::program::<Crane>("crane").outline();
    let cases = "all\tCrane { command: None, all: true, load: None }\n-x\texit 9";
    let read = |mut arguments: Vec<OsString>| {
        if arguments[0] == "all" {
            arguments[0] = "--all".into();
        }
        cli::read::<Crane>("crane", "0", arguments, |_| None).map_err(|stop| stop.with_usage_code(9))
    };
    assert_eq!(cli::differences_with("crane", &outline, cases, read), Vec::<String>::new());
    assert_eq!(cli::differences::<Crane>("crane", &outline, cases).len(), 2);
}

kernoid_runtime::commands! {
    struct Seeds {
        #[arg(long, global)]
        quiet: bool,
        #[arg(command)]
        command: SeedsCommand,
    }
}

kernoid_runtime::commands! {
    enum SeedsCommand {
        List {
            #[arg(flatten)]
            args: Listing,
        },
    }
}

kernoid_runtime::commands! {
    #[one_of(all, bed)]
    struct Listing {
        #[arg(long, env = "SEEDS_ALL")]
        all: bool,
        #[arg(long)]
        bed: Option<u8>,
        #[arg(long, global)]
        long: bool,
        #[arg(command, alone)]
        command: Option<ListingCommand>,
    }
}

kernoid_runtime::commands! {
    enum ListingCommand {
        #[command(alias = "new")]
        Add { name: String },
    }
}

#[test]
fn a_subcommand_or_arguments_of_ones_own() {
    let read = |args: &[&str]| {
        let set = |name: &str| (name == "SEEDS_ALL" && args[0] == "--quiet").then(|| "true".into());
        cli::read::<Seeds>("seeds", "1", args, set).map(|seeds| format!("{:?}", seeds.command))
    };
    let listing = |all, bed, long, command| {
        format!("List {{ args: Listing {{ all: {all}, bed: {bed}, long: {long}, command: {command} }} }}")
    };
    assert_eq!(read(&["list", "--bed=3"]).unwrap(), listing(false, "Some(3)", false, "None"));
    // What the command requires it requires without a subcommand; global options go with both.
    let add = "Some(Add { name: \"pea\" })";
    assert_eq!(read(&["list", "add", "pea"]).unwrap(), listing(false, "None", false, add));
    assert_eq!(read(&["list", "--long", "add", "pea"]).unwrap(), listing(false, "None", true, add));
    assert_eq!(read(&["list", "add", "pea", "--long"]).unwrap(), listing(false, "None", true, add));
    // Nor does a variable of the environment count as given.
    assert_eq!(read(&["--quiet", "list", "add", "pea"]).unwrap(), listing(true, "None", false, add));
    let stop = read(&["list"]).unwrap_err();
    assert!(stop.why == Why::Wrong && stop.text.contains("<--all|--bed <BED>>"), "{}", stop.text);
    let stop = read(&["list", "--all", "new", "pea"]).unwrap_err();
    assert_eq!((stop.why, stop.code), (Why::Wrong, 2));
    assert_eq!(
        stop.text,
        "error: '--all' cannot be used with the subcommand 'add'\n\n\
         Usage: seeds list [OPTIONS] <--all|--bed <BED>>\n       seeds list <COMMAND>\n\n\
         For more information, try '--help'.\n"
    );
    assert_eq!(read(&["list", "--all", "add", "--help"]).unwrap_err().why, Why::Asked);
    assert!(cli::program::<Seeds>("seeds").outline().contains("\nlist optional-subcommand subcommand-alone\n"));
}

#[test]
fn a_program_knows_why_it_stops() {
    let why = |args: &[&str]| cli::read::<Seeds>("seeds", "1", args, |_| None).unwrap_err().why;
    for asked in [&["--help"][..], &["-h"], &["--version"], &["-V"], &["help"], &["help", "list"], &["list", "-h"]] {
        assert_eq!(why(asked), Why::Asked, "{asked:?}");
    }
    assert_eq!(why(&[]), Why::NoSubcommand);
    for wrong in [&["lisst"][..], &["--nothing"], &["help", "nothing"], &["list", "--bed=x"], &["list", "add"]] {
        assert_eq!(why(wrong), Why::Wrong, "{wrong:?}");
    }
}

#[test]
fn a_program_says_how_a_command_is_called() {
    let program = cli::program::<Seeds>("seeds");
    assert_eq!(program.usage("seeds"), "Usage: seeds [OPTIONS] <COMMAND>");
    let add = program.subcommand("list").and_then(|list| list.subcommand("new")).unwrap();
    assert_eq!(add.usage("seeds list add"), "Usage: seeds list add <NAME>");
    let stop = add.wrong("seeds list add", "no such seed");
    assert_eq!((stop.why, stop.with_usage_code(64).code), (Why::Wrong, 64));
}
