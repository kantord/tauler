//! One workspace list over several machines.
//!
//! Each machine runs its own Sway. [`Workspaces`] merges what they report and
//! decides which machine a Sway command belongs to. Pure: no I/O and no Sway
//! connection; the caller feeds in each machine's list and sends the [`Route`].

/// One workspace as a machine's Sway reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    /// -1 for unnumbered names.
    pub num: i32,
    pub name: String,
    /// This machine's own Sway has it focused.
    pub focused: bool,
    pub urgent: bool,
}

/// One line of the merged list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Machine index.
    pub machine: usize,
    pub num: i32,
    pub name: String,
    /// Set only for the shown machine's focused workspace.
    pub focused: bool,
    pub urgent: bool,
}

/// Where a command goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub machine: usize,
    /// What to send to that machine's Sway.
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteError {
    UnknownMachine(String),
    CannotMoveBetweenMachines { from: usize, to: usize },
    MissingArgument,
}

#[derive(Debug)]
pub struct Workspaces {
    machines: Vec<String>,
    /// Workspace name to machine index.
    pins: Vec<(String, usize)>,
    /// Indexed by machine.
    lists: Vec<Vec<Workspace>>,
    current: usize,
}

impl Workspaces {
    /// `pins` pairs a workspace name with a machine name.
    pub fn new(machines: Vec<String>, pins: Vec<(String, String)>) -> Result<Self, RouteError> {
        let pins = pins
            .into_iter()
            .map(|(workspace, machine)| Ok((workspace, machine_index(&machines, &machine)?)))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            lists: vec![Vec::new(); machines.len()],
            machines,
            pins,
            current: 0,
        })
    }

    pub fn current(&self) -> usize {
        self.current
    }

    pub fn set_current(&mut self, machine: usize) {
        if machine < self.machines.len() {
            self.current = machine;
        }
    }

    /// Replaces that machine's list.
    pub fn update(&mut self, machine: usize, workspaces: Vec<Workspace>) {
        if let Some(list) = self.lists.get_mut(machine) {
            *list = workspaces;
        }
    }

    pub fn merged(&self) -> Vec<Entry> {
        let mut entries: Vec<Entry> = self
            .lists
            .iter()
            .enumerate()
            .flat_map(|(machine, list)| {
                list.iter().map(move |w| Entry {
                    machine,
                    num: w.num,
                    name: w.name.clone(),
                    focused: machine == self.current && w.focused,
                    urgent: w.urgent,
                })
            })
            .collect();
        // Stable, so ties keep machine order and unnumbered ones keep Sway's.
        entries.sort_by_key(|e| (e.num < 0, e.num.max(-1)));
        entries
    }

    pub fn route(&self, command: &str) -> Result<Route, RouteError> {
        let words = words(command);
        match words.first() {
            Some((_, w)) if w.eq_ignore_ascii_case("workspace") => {
                self.route_switch(command, &words[1..])
            }
            Some((_, w)) if w.eq_ignore_ascii_case("move") => self.route_move(command, &words[1..]),
            _ => Ok(self.unchanged(command)),
        }
    }

    /// Whether `route` leads to the workspace its machine is already on, so that showing
    /// that machine is all there is to do.
    pub fn is_already_there(&self, route: &Route) -> bool {
        let words = words(&route.command);
        let Some(((_, verb), mut args)) = words.split_first() else {
            return false;
        };
        while args
            .first()
            .is_some_and(|(_, w)| w.eq_ignore_ascii_case("--no-auto-back-and-forth"))
        {
            args = &args[1..];
        }
        if !verb.eq_ignore_ascii_case("workspace") || args.is_empty() {
            return false;
        }
        let Ok(Some(spec)) = Spec::parse(&route.command, args) else {
            return false;
        };
        self.lists.get(route.machine).is_some_and(|list| {
            list.iter()
                .any(|w| w.focused && spec.matches(&w.name, Some(w.num)))
        })
    }

    /// `args` is what follows `workspace`.
    fn route_switch(&self, command: &str, args: &[(usize, &str)]) -> Result<Route, RouteError> {
        if args.is_empty() {
            return Ok(self.unchanged(command));
        }
        let mut rest = args;
        let mut chosen = None;
        let mut command = command.to_string();
        // Byte range of `--machine NAME`, which Sway must not see.
        let mut cut = None;
        while let Some(&(start, flag)) = rest.first() {
            if flag.eq_ignore_ascii_case("--no-auto-back-and-forth") {
                rest = &rest[1..];
            } else if flag.eq_ignore_ascii_case("--machine") {
                let &(_, name) = rest.get(1).ok_or(RouteError::MissingArgument)?;
                chosen = Some(machine_index(&self.machines, &unquote(name))?);
                rest = &rest[2..];
                cut = Some(start..rest.first().map_or(command.len(), |&(next, _)| next));
            } else {
                break;
            }
        }
        if rest.is_empty() {
            return Err(RouteError::MissingArgument);
        }
        if let Some(machine) = chosen {
            if let Some(range) = cut {
                command.replace_range(range, "");
            }
            return Ok(Route { machine, command });
        }

        let first = rest[0].1.to_ascii_lowercase();
        if rest.len() == 1 && (first == "next" || first == "prev") {
            return Ok(self
                .step(first == "next")
                .unwrap_or_else(|| self.unchanged(&command)));
        }
        let machine = self.target(&command, rest)?;
        Ok(Route { machine, command })
    }

    /// `args` is what follows `move`.
    fn route_move(&self, command: &str, args: &[(usize, &str)]) -> Result<Route, RouteError> {
        let mut rest = args;
        let mut skip = |options: &[&str]| {
            let found = rest
                .first()
                .is_some_and(|(_, w)| options.iter().any(|o| w.eq_ignore_ascii_case(o)));
            if found {
                rest = &rest[1..];
            }
            found
        };
        skip(&["--no-auto-back-and-forth"]);
        let container = skip(&["container", "window"]);
        let to = skip(&["to"]);
        // A bare `move workspace ...` moves the workspace itself to an output.
        if !(skip(&["workspace"]) && (container || to)) {
            return Ok(self.unchanged(command));
        }
        skip(&["--no-auto-back-and-forth"]);
        if rest.is_empty() {
            return Err(RouteError::MissingArgument);
        }
        let machine = self.target(command, rest)?;
        if machine != self.current {
            return Err(RouteError::CannotMoveBetweenMachines {
                from: self.current,
                to: machine,
            });
        }
        Ok(self.unchanged(command))
    }

    /// The machine owning the workspace that `spec` (`[number] NAME`) refers to.
    fn target(&self, command: &str, spec: &[(usize, &str)]) -> Result<usize, RouteError> {
        let Some(spec) = Spec::parse(command, spec)? else {
            return Ok(self.current);
        };
        let matches = |other: &str, num: Option<i32>| spec.matches(other, num);
        let has = |machine: usize| {
            self.lists
                .get(machine)
                .is_some_and(|list| list.iter().any(|w| matches(&w.name, Some(w.num))))
        };
        if has(self.current) {
            return Ok(self.current);
        }
        let pinned = || {
            self.pins
                .iter()
                .find(|(pin, _)| matches(pin, leading_number(pin)))
                .map(|&(_, machine)| machine)
        };
        Ok((0..self.lists.len())
            .find(|&m| has(m))
            .or_else(pinned)
            .unwrap_or(self.current))
    }

    /// `next`/`prev` over the merged list; `None` if nothing in it is focused.
    fn step(&self, forward: bool) -> Option<Route> {
        let entries = self.merged();
        let at = entries.iter().position(|e| e.focused)?;
        let offset = if forward { 1 } else { entries.len() - 1 };
        let entry = &entries[(at + offset) % entries.len()];
        let name = entry.name.replace('\\', r"\\").replace('"', r#"\""#);
        Some(Route {
            machine: entry.machine,
            command: format!(r#"workspace "{name}""#),
        })
    }

    fn unchanged(&self, command: &str) -> Route {
        Route {
            machine: self.current,
            command: command.to_string(),
        }
    }
}

/// The workspace a `[number] NAME` argument names.
struct Spec {
    by_number: bool,
    name: String,
}

impl Spec {
    /// `None` for Sway's keywords, which name no particular workspace.
    fn parse(command: &str, spec: &[(usize, &str)]) -> Result<Option<Self>, RouteError> {
        let by_number = spec[0].1.eq_ignore_ascii_case("number");
        let spec = &spec[usize::from(by_number)..];
        let &(start, _) = spec.first().ok_or(RouteError::MissingArgument)?;
        let raw = command[start..].trim_end();
        const KEYWORDS: [&str; 6] = [
            "next",
            "prev",
            "next_on_output",
            "prev_on_output",
            "back_and_forth",
            "current",
        ];
        if !by_number && KEYWORDS.iter().any(|k| raw.eq_ignore_ascii_case(k)) {
            return Ok(None);
        }
        Ok(Some(Self {
            by_number,
            name: unquote(raw),
        }))
    }

    fn matches(&self, name: &str, num: Option<i32>) -> bool {
        if self.by_number {
            let number = leading_number(&self.name);
            number.is_some() && num == number
        } else {
            name == self.name
        }
    }
}

fn machine_index(machines: &[String], name: &str) -> Result<usize, RouteError> {
    machines
        .iter()
        .position(|m| m == name)
        .ok_or_else(|| RouteError::UnknownMachine(name.to_string()))
}

/// Whitespace-separated words with their byte offsets.
fn words(command: &str) -> Vec<(usize, &str)> {
    command
        .split_whitespace()
        .map(|w| (w.as_ptr() as usize - command.as_ptr() as usize, w))
        .collect()
}

/// Strips one pair of surrounding quotes and the backslash escapes inside them.
fn unquote(text: &str) -> String {
    let inner = ['"', '\'']
        .iter()
        .find_map(|&q| text.strip_prefix(q)?.strip_suffix(q));
    let Some(inner) = inner else {
        return text.to_string();
    };
    let mut chars = inner.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' {
            chars.next().unwrap_or(c)
        } else {
            c
        });
    }
    out
}

/// The number Sway gives a workspace of this name.
fn leading_number(name: &str) -> Option<i32> {
    let end = name
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(name.len());
    name[..end].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: usize = 0;
    const WORK: usize = 1;
    const LAB: usize = 2;

    fn ws(num: i32, name: &str) -> Workspace {
        Workspace {
            num,
            name: name.to_string(),
            focused: false,
            urgent: false,
        }
    }

    fn focused(num: i32, name: &str) -> Workspace {
        Workspace {
            focused: true,
            ..ws(num, name)
        }
    }

    fn entry(machine: usize, num: i32, name: &str) -> Entry {
        Entry {
            machine,
            num,
            name: name.to_string(),
            focused: false,
            urgent: false,
        }
    }

    fn machines() -> Vec<String> {
        vec!["home".into(), "work".into(), "lab".into()]
    }

    /// Three machines (home, work, lab), home current.
    fn pinned(pins: &[(&str, &str)]) -> Workspaces {
        let pins = pins
            .iter()
            .map(|(w, m)| (w.to_string(), m.to_string()))
            .collect();
        Workspaces::new(machines(), pins).unwrap()
    }

    fn boxes() -> Workspaces {
        pinned(&[])
    }

    fn to(machine: usize, command: &str) -> Result<Route, RouteError> {
        Ok(Route {
            machine,
            command: command.to_string(),
        })
    }

    #[test]
    fn first_machine_is_current_at_first() {
        assert_eq!(boxes().current(), HOME);
    }

    #[test]
    fn set_current_changes_the_current_machine() {
        let mut w = boxes();
        w.set_current(WORK);
        assert_eq!(w.current(), WORK);
    }

    #[test]
    fn pin_naming_no_machine_is_rejected() {
        let result = Workspaces::new(machines(), vec![("7".into(), "nas".into())]);
        assert_eq!(result.err(), Some(RouteError::UnknownMachine("nas".into())));
    }

    #[test]
    fn update_replaces_that_machines_list() {
        let mut w = boxes();
        w.update(HOME, vec![ws(1, "1")]);
        w.update(WORK, vec![ws(2, "2")]);
        w.update(HOME, vec![ws(3, "3")]);
        assert_eq!(w.merged(), vec![entry(WORK, 2, "2"), entry(HOME, 3, "3")]);
    }

    #[test]
    fn merged_orders_numbered_by_number_then_unnumbered_by_machine_and_sway_order() {
        let mut w = boxes();
        w.update(WORK, vec![ws(-1, "zoo"), ws(-1, "abc"), ws(2, "2")]);
        w.update(HOME, vec![ws(-1, "mail"), ws(10, "10"), ws(3, "3")]);
        assert_eq!(
            w.merged(),
            vec![
                entry(WORK, 2, "2"),
                entry(HOME, 3, "3"),
                entry(HOME, 10, "10"),
                entry(HOME, -1, "mail"),
                entry(WORK, -1, "zoo"),
                entry(WORK, -1, "abc"),
            ]
        );
    }

    #[test]
    fn merged_keeps_the_same_number_from_two_machines_in_machine_order() {
        let mut w = boxes();
        w.update(WORK, vec![ws(7, "7")]);
        w.update(HOME, vec![ws(7, "7")]);
        assert_eq!(w.merged(), vec![entry(HOME, 7, "7"), entry(WORK, 7, "7")]);
    }

    #[test]
    fn merged_marks_only_the_current_machines_focused_workspace() {
        let mut w = boxes();
        w.update(HOME, vec![focused(1, "1")]);
        w.update(WORK, vec![focused(2, "2")]);
        w.set_current(WORK);
        let flags: Vec<bool> = w.merged().iter().map(|e| e.focused).collect();
        assert_eq!(flags, vec![false, true]);
    }

    #[test]
    fn merged_keeps_urgent_from_every_machine() {
        let mut w = boxes();
        w.update(
            WORK,
            vec![Workspace {
                urgent: true,
                ..ws(2, "2")
            }],
        );
        assert!(w.merged()[0].urgent);
    }

    #[test]
    fn workspace_stays_on_the_current_machine_when_it_has_it() {
        let mut w = pinned(&[("7", "lab")]);
        w.update(HOME, vec![ws(7, "7")]);
        w.update(WORK, vec![ws(7, "7")]);
        w.set_current(WORK);
        assert_eq!(w.route("workspace 7"), to(WORK, "workspace 7"));
    }

    #[test]
    fn workspace_goes_to_the_lowest_other_machine_that_has_it_over_a_pin() {
        let mut w = pinned(&[("7", "lab")]);
        w.update(LAB, vec![ws(7, "7")]);
        w.update(WORK, vec![ws(7, "7")]);
        assert_eq!(w.route("workspace 7"), to(WORK, "workspace 7"));
    }

    #[test]
    fn workspace_nobody_has_goes_to_the_pinned_machine() {
        let w = pinned(&[("7", "lab")]);
        assert_eq!(w.route("workspace 7"), to(LAB, "workspace 7"));
    }

    #[test]
    fn workspace_nobody_has_and_unpinned_goes_to_the_current_machine() {
        let mut w = boxes();
        w.set_current(WORK);
        assert_eq!(w.route("workspace 7"), to(WORK, "workspace 7"));
    }

    #[test]
    fn workspace_number_matches_by_number() {
        let mut w = boxes();
        w.update(WORK, vec![ws(7, "7: web")]);
        assert_eq!(
            w.route("workspace number 7"),
            to(WORK, "workspace number 7")
        );
    }

    #[test]
    fn plain_workspace_matches_by_exact_name() {
        let mut w = boxes();
        w.update(WORK, vec![ws(7, "7: web")]);
        assert_eq!(w.route("workspace 7"), to(HOME, "workspace 7"));
    }

    #[test]
    fn workspace_number_uses_the_pin_for_that_number() {
        let w = pinned(&[("7", "lab")]);
        assert_eq!(w.route("workspace number 7"), to(LAB, "workspace number 7"));
    }

    #[test]
    fn workspace_name_may_be_quoted_and_contain_spaces() {
        let mut w = boxes();
        w.update(WORK, vec![ws(-1, "my mail")]);
        assert_eq!(
            w.route(r#"workspace "my mail""#),
            to(WORK, r#"workspace "my mail""#)
        );
    }

    #[test]
    fn workspace_machine_overrides_where_the_workspace_is() {
        let mut w = boxes();
        w.update(HOME, vec![ws(7, "7")]);
        assert_eq!(
            w.route("workspace --machine work 7"),
            to(WORK, "workspace 7")
        );
    }

    #[test]
    fn workspace_machine_works_with_number() {
        let w = boxes();
        assert_eq!(
            w.route("workspace --machine work number 7"),
            to(WORK, "workspace number 7")
        );
    }

    #[test]
    fn workspace_machine_naming_no_machine_is_an_error() {
        assert_eq!(
            boxes().route("workspace --machine nas 7"),
            Err(RouteError::UnknownMachine("nas".into()))
        );
    }

    #[test]
    fn workspace_machine_without_a_workspace_is_missing_an_argument() {
        assert_eq!(
            boxes().route("workspace --machine work"),
            Err(RouteError::MissingArgument)
        );
    }

    /// home: 1, 3; work: 2. `current` shows the focused workspace `num`.
    fn walkable(current: usize, num: i32) -> Workspaces {
        let mut w = boxes();
        let make = |n: i32| {
            let name = n.to_string();
            Workspace {
                focused: n == num,
                ..ws(n, &name)
            }
        };
        w.update(HOME, vec![make(1), make(3)]);
        w.update(WORK, vec![make(2)]);
        w.set_current(current);
        w
    }

    #[test]
    fn workspace_next_walks_the_merged_list_across_machines() {
        let w = walkable(HOME, 1);
        assert_eq!(w.route("workspace next"), to(WORK, r#"workspace "2""#));
    }

    #[test]
    fn workspace_prev_walks_the_merged_list_across_machines() {
        let w = walkable(HOME, 3);
        assert_eq!(w.route("workspace prev"), to(WORK, r#"workspace "2""#));
    }

    #[test]
    fn workspace_next_wraps_from_last_to_first() {
        let w = walkable(HOME, 3);
        assert_eq!(w.route("workspace next"), to(HOME, r#"workspace "1""#));
    }

    #[test]
    fn workspace_prev_wraps_from_first_to_last() {
        let w = walkable(HOME, 1);
        assert_eq!(w.route("workspace prev"), to(HOME, r#"workspace "3""#));
    }

    #[test]
    fn workspace_next_escapes_quotes_and_backslashes_in_the_name() {
        let mut w = boxes();
        w.update(HOME, vec![focused(1, "1")]);
        w.update(WORK, vec![ws(-1, r#"say "hi" \o/"#)]);
        assert_eq!(
            w.route("workspace next"),
            to(WORK, r#"workspace "say \"hi\" \\o/""#)
        );
    }

    #[test]
    fn workspace_next_and_prev_without_a_focused_entry_stay_on_the_current_machine() {
        let mut w = boxes();
        w.set_current(WORK);
        for command in ["workspace next", "workspace prev"] {
            assert_eq!(w.route(command), to(WORK, command), "empty list");
        }
        w.update(HOME, vec![focused(1, "1")]);
        for command in ["workspace next", "workspace prev"] {
            assert_eq!(w.route(command), to(WORK, command), "nothing focused");
        }
    }

    #[test]
    fn workspace_keywords_are_never_treated_as_names() {
        let mut w = pinned(&[("back_and_forth", "lab")]);
        w.update(
            WORK,
            vec![
                ws(-1, "back_and_forth"),
                ws(-1, "next_on_output"),
                ws(-1, "prev_on_output"),
            ],
        );
        for command in [
            "workspace back_and_forth",
            "workspace next_on_output",
            "workspace prev_on_output",
        ] {
            assert_eq!(w.route(command), to(HOME, command));
        }
    }

    #[test]
    fn workspace_no_auto_back_and_forth_is_skipped_for_routing_and_kept_in_the_command() {
        let mut w = boxes();
        w.update(WORK, vec![ws(7, "7")]);
        let command = "workspace --no-auto-back-and-forth 7";
        assert_eq!(w.route(command), to(WORK, command));
    }

    const MOVES: [&str; 4] = [
        "move container to workspace 3",
        "move container to workspace number 3",
        "move to workspace 3",
        "move window to workspace 3",
    ];

    #[test]
    fn move_to_a_workspace_on_the_current_machine_is_sent_unchanged() {
        let mut w = boxes();
        w.update(WORK, vec![ws(3, "3")]);
        w.set_current(WORK);
        for command in MOVES {
            assert_eq!(w.route(command), to(WORK, command));
        }
    }

    #[test]
    fn move_to_a_workspace_on_another_machine_is_an_error() {
        let mut w = boxes();
        w.update(WORK, vec![ws(3, "3")]);
        for command in MOVES {
            assert_eq!(
                w.route(command),
                Err(RouteError::CannotMoveBetweenMachines {
                    from: HOME,
                    to: WORK
                }),
                "{command}"
            );
        }
    }

    #[test]
    fn move_to_a_workspace_pinned_elsewhere_is_an_error() {
        let w = pinned(&[("3", "lab")]);
        assert_eq!(
            w.route("move container to workspace number 3"),
            Err(RouteError::CannotMoveBetweenMachines {
                from: HOME,
                to: LAB
            })
        );
    }

    #[test]
    fn other_commands_go_to_the_current_machine_unchanged() {
        let mut w = boxes();
        w.set_current(WORK);
        for command in ["exec foot", "focus left"] {
            assert_eq!(w.route(command), to(WORK, command));
        }
    }

    #[test]
    fn keywords_match_case_insensitively() {
        let mut w = boxes();
        w.update(WORK, vec![ws(7, "7: web")]);
        assert_eq!(
            w.route("WORKSPACE Number 7"),
            to(WORK, "WORKSPACE Number 7")
        );
        assert_eq!(
            w.route("Move Container To Workspace NUMBER 7"),
            Err(RouteError::CannotMoveBetweenMachines {
                from: HOME,
                to: WORK
            })
        );
    }

    /// home focused on 1; work focused on `7: web`, also has 3; lab focused on `my mail`.
    fn settled() -> Workspaces {
        let mut w = boxes();
        w.update(HOME, vec![focused(1, "1")]);
        w.update(WORK, vec![ws(3, "3"), focused(7, "7: web")]);
        w.update(LAB, vec![focused(-1, "my mail")]);
        w
    }

    /// Routes `command` as a caller would and asks whether it is already there.
    fn already(w: &Workspaces, command: &str) -> bool {
        let route = w.route(command).unwrap();
        w.is_already_there(&route)
    }

    #[test]
    fn already_there_when_another_machine_is_focused_on_the_named_workspace() {
        let mut w = settled();
        w.set_current(WORK);
        assert!(already(&w, "workspace 1"));
    }

    #[test]
    fn already_there_when_another_machine_is_focused_on_the_numbered_workspace() {
        assert!(already(&settled(), "workspace number 7"));
    }

    #[test]
    fn already_there_when_another_machine_is_focused_on_the_quoted_workspace() {
        assert!(already(&settled(), r#"workspace "my mail""#));
    }

    #[test]
    fn already_there_when_next_lands_on_another_machines_focused_workspace() {
        let mut w = boxes();
        w.update(HOME, vec![focused(1, "1")]);
        w.update(WORK, vec![focused(2, "2")]);
        assert!(already(&w, "workspace next"));
    }

    #[test]
    fn not_already_there_when_the_machine_is_focused_elsewhere() {
        assert!(!already(&settled(), "workspace 3"));
    }

    #[test]
    fn not_already_there_when_the_workspace_does_not_exist_there() {
        assert!(!already(&settled(), "workspace 9"));
        assert!(!already(&settled(), "workspace --machine work 1"));
    }

    #[test]
    fn not_already_there_for_other_commands() {
        for command in ["focus left", "move container to workspace 1"] {
            assert!(!already(&settled(), command), "{command}");
        }
    }

    #[test]
    fn not_already_there_for_workspace_keywords() {
        let mut w = settled();
        w.update(HOME, vec![focused(-1, "back_and_forth")]);
        assert!(!already(&w, "workspace back_and_forth"));
    }
}
