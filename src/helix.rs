const TAIL: usize = 200;
const MODES: [&str; 3] = ["NOR", "INS", "SEL"];
const PROMPTS: [&str; 6] = [":", "search:", "select:", "split:", "keep:", "remove:"];

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum State {
    Idle,
    Busy,
    Modified,
    Unknown,
}

pub fn state(screen: &str) -> State {
    let lines: Vec<&str> = screen.lines().collect();
    let lines = &lines[lines.len().saturating_sub(TAIL)..];
    let mut found = false;
    let mut busy = false;
    for status in lines.iter().flat_map(|line| line.split('│')).filter_map(status) {
        if status.modified {
            return State::Modified;
        }
        found = true;
        busy |= status.mode != "NOR";
    }
    if !found {
        return State::Unknown;
    }
    let last = lines.last().map_or("", |line| line.trim_start());
    if busy || PROMPTS.iter().any(|prompt| last.starts_with(prompt)) {
        return State::Busy;
    }
    State::Idle
}

struct Status<'a> {
    mode: &'a str,
    modified: bool,
}

fn status(segment: &str) -> Option<Status<'_>> {
    let segment = segment.trim_start();
    let mode = MODES.into_iter().find(|mode| {
        segment
            .strip_prefix(mode)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    })?;
    Some(Status {
        mode,
        modified: segment.contains("[+]"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_mode_and_the_modified_mark_from_status_lines() {
        let code = "   1 fn main() {\n   2 }\n";
        let screen = |status: &str, last: &str| format!("{code} {status}\n{last}\n");
        assert_eq!(state(&screen("NOR   src/main.rs   1 sel  1:1", "")), State::Idle);
        assert_eq!(state(&screen("NOR   src/main.rs   1 sel  1:1", "Loaded 1 file.")), State::Idle);
        assert_eq!(state(&screen("NOR   src/main.rs[+]   1 sel  1:1", "")), State::Modified);
        assert_eq!(state(&screen("INS   src/main.rs   1 sel  1:1", "")), State::Busy);
        assert_eq!(state(&screen("SEL   src/main.rs   1 sel  1:1", "")), State::Busy);
        assert_eq!(state(&screen("NOR   src/main.rs   1 sel  1:1", ":reload")), State::Busy);
        assert_eq!(state(&screen("NOR   src/main.rs   1 sel  1:1", "search:foo")), State::Busy);
        assert_eq!(state("❯ ls\nNORMAL.txt  a[+].txt\n❯ \n"), State::Unknown);
        assert_eq!(state(""), State::Unknown);
    }

    #[test]
    fn checks_every_split_inside_one_pane() {
        let split = " NOR   a.rs   1 sel  1:1 │ NOR   b.rs[+]   1 sel  3:1\n";
        assert_eq!(state(split), State::Modified);
        let editing = " NOR   a.rs   1 sel  1:1 │ INS   b.rs   1 sel  3:1\n";
        assert_eq!(state(editing), State::Busy);
        let stacked = " NOR   a.rs   1 sel  1:1\n   1 text\n NOR   b.rs   1 sel  3:1\n";
        assert_eq!(state(stacked), State::Idle);
    }
}
