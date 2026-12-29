//! Which programs does a shell command line run, and is one of them risky?
//!
//! Backs the permission gate in [`crate::config::Config::should_wrap_bash`]: a
//! wrapped command is auto-approved, so a command the user's rules should see
//! has to be recognised however it is spelled. This is a small lexer, not a
//! shell: it understands quoting, comments, separators, pipelines and
//! substitutions, and does not expand variables or aliases. A determined
//! author can still hide a command from it (`x=rm; $x …`).

use std::iter::Peekable;
use std::str::Chars;

/// One simple command found in a command line.
#[derive(Debug, Default, Clone)]
pub struct Cmd {
    /// Words with their quoting removed. Leading `FOO=1` assignments and shell
    /// keywords are dropped, so the first word is the program.
    pub words: Vec<String>,
    /// Commands joined by `|` share a pipeline id.
    pipeline: usize,
    /// Index of the command this one is substituted into (`$(…)`, `<(…)`).
    host: Option<usize>,
    /// Heredoc body, and whether its delimiter was quoted (no expansion).
    heredoc: Option<(String, bool)>,
}

impl Cmd {
    /// The command as typed and, for `sudo -u x ssh h` or `/usr/bin/ssh h`, as
    /// the program it ends up running.
    pub fn invocations(&self) -> Vec<String> {
        views(&self.words)
            .into_iter()
            .flat_map(|v| {
                let args = &v[1..];
                [v[0].as_str(), program(&v[0])].map(|p| {
                    std::iter::once(p).chain(args.iter().map(String::as_str)).collect::<Vec<_>>().join(" ")
                })
            })
            .collect()
    }
}

/// Nesting of `sh -c '…'` / `eval '…'` strings that is followed.
const MAX_NESTING: usize = 4;

const SHELLS: [&str; 6] = ["sh", "bash", "zsh", "dash", "ksh", "ash"];
const INTERPRETERS: [&str; 5] = ["python", "python3", "node", "perl", "ruby"];
/// Places a wrapped program is looked for in one command.
const MAX_VIEWS: usize = 32;
/// Programs that run the program named in their arguments.
const WRAPPERS: [&str; 15] = [
    "sudo", "doas", "env", "command", "builtin", "exec", "nohup", "time", "timeout", "nice",
    "ionice", "stdbuf", "setsid", "xargs", "busybox",
];
const KEYWORDS: [&str; 10] = ["if", "then", "else", "elif", "do", "while", "until", "!", "{", "}"];

/// Every simple command in `line`, including those inside substitutions,
/// `sh -c` strings and heredocs fed to a shell.
pub fn commands(line: &str) -> Vec<Cmd> {
    let mut out = lex(line);
    let mut todo: Vec<String> = out.iter_mut().flat_map(take_scripts).collect();
    for _ in 0..MAX_NESTING {
        let mut next = Vec::new();
        for mut found in todo.iter().map(|script| lex(script)) {
            next.extend(found.iter_mut().flat_map(take_scripts));
            out.append(&mut found);
        }
        todo = next;
    }
    out.retain(|c| !c.words.is_empty());
    out
}

fn program(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Removes and returns the scripts `c` runs: `sh -c <string>`, `eval <words>`,
/// a heredoc on a shell's stdin, and substitutions in an unquoted heredoc.
fn take_scripts(c: &mut Cmd) -> Vec<String> {
    let mut scripts = Vec::new();
    if let Some((body, quoted)) = c.heredoc.take() {
        if views(&c.words).into_iter().any(runs_stdin) {
            scripts.push(body);
        } else if !quoted && (body.contains("$(") || body.contains('`')) {
            scripts.push(format!("echo \"{}\"", body.replace('"', " ")));
        }
    }
    let mut start = None;
    for v in views(&c.words) {
        let offset = c.words.len() - v.len();
        let p = program(&v[0]);
        if p == "eval" && v.len() > 1 {
            start = Some((offset + 1, false));
        } else if SHELLS.contains(&p) {
            let flag = v.iter().position(|w| short_flag(w, &['c']));
            start = flag.filter(|i| i + 1 < v.len()).map(|i| (offset + i + 1, true));
        }
        if start.is_some() {
            break;
        }
    }
    if let Some((i, one_word)) = start {
        let mut rest = c.words.split_off(i);
        scripts.push(if one_word { rest.swap_remove(0) } else { rest.join(" ") });
    }
    scripts
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(k, _)| {
        !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

/// What a level of nesting returns to when it closes.
struct Frame {
    cmd: usize,
    word: Option<String>,
    in_double: bool,
    is_target: bool,
    closer: char,
    pipeline: usize,
    host: Option<usize>,
}

/// Consumes a heredoc body up to its delimiter line; `None` (and nothing
/// consumed) when there is no such line.
fn take_heredoc(it: &mut Peekable<Chars>, delimiter: &str, strip_tabs: bool) -> Option<String> {
    let mut probe = it.clone();
    let mut body = String::new();
    while probe.peek().is_some() {
        let line: String = probe.by_ref().take_while(|c| *c != '\n').collect();
        let text = if strip_tabs { line.trim_start_matches('\t') } else { &line };
        if text == delimiter {
            *it = probe;
            return Some(body);
        }
        body.push_str(text);
        body.push('\n');
    }
    None
}

struct Heredoc {
    cmd: usize,
    delimiter: String,
    quoted: bool,
    strip_tabs: bool,
}

/// Reads the delimiter after `<<`.
fn heredoc_start(it: &mut Peekable<Chars>, cmd: usize) -> Heredoc {
    let strip_tabs = it.next_if_eq(&'-').is_some();
    while it.next_if(|c| matches!(c, ' ' | '\t')).is_some() {}
    let mut h = Heredoc { cmd, delimiter: String::new(), quoted: false, strip_tabs };
    while let Some(c) = it.next_if(|c| !c.is_whitespace() && !";|&<>()".contains(*c)) {
        match c {
            '\'' | '"' => {
                h.quoted = true;
                h.delimiter.extend(it.by_ref().take_while(|x| *x != c));
            }
            '\\' => h.quoted = true,
            _ => h.delimiter.push(c),
        }
    }
    h
}

fn lex(line: &str) -> Vec<Cmd> {
    let mut out: Vec<Cmd> = vec![Cmd::default()];
    let (mut cmd, mut pipeline, mut pipelines, mut host) = (0usize, 0usize, 1usize, None);
    let mut word: Option<String> = None;
    let mut in_double = false;
    // The word being read is a redirection's file, not an argument.
    let mut is_target = false;
    let mut heredocs: Vec<Heredoc> = Vec::new();
    let mut unterminated = false;
    let mut stack: Vec<Frame> = Vec::new();
    let mut it = line.chars().peekable();

    fn end_word(c: &mut Cmd, word: &mut Option<String>, is_target: &mut bool) {
        if let Some(w) = word.take() {
            let skipped = std::mem::take(is_target)
                || c.words.is_empty() && (is_assignment(&w) || KEYWORDS.contains(&w.as_str()));
            if !skipped {
                c.words.push(w);
            }
        }
    }

    while let Some(ch) = it.next() {
        // Substitutions open in plain text and in double quotes alike.
        let opens = match ch {
            '`' => stack.last().map(|f| f.closer) != Some('`'),
            '$' | '<' | '>' if it.peek() == Some(&'(') && (ch == '$' || !in_double) => {
                it.next();
                true
            }
            '(' => !in_double,
            _ => false,
        };
        if opens {
            stack.push(Frame {
                cmd,
                word: word.take(),
                in_double,
                is_target: std::mem::take(&mut is_target),
                closer: if ch == '`' { '`' } else { ')' },
                pipeline,
                host,
            });
            host = (ch != '(').then_some(cmd);
            in_double = false;
            pipeline = pipelines;
            pipelines += 1;
            cmd = out.len();
            out.push(Cmd { pipeline, host, ..Cmd::default() });
            continue;
        }
        if in_double {
            match ch {
                '"' => in_double = false,
                '\\' => word.get_or_insert_with(String::new).extend(it.next()),
                _ => word.get_or_insert_with(String::new).push(ch),
            }
            continue;
        }
        if stack.last().is_some_and(|f| f.closer == ch) {
            end_word(&mut out[cmd], &mut word, &mut is_target);
            let f = stack.pop().expect("checked above");
            (cmd, in_double, pipeline, host) = (f.cmd, f.in_double, f.pipeline, f.host);
            is_target = f.is_target;
            // Its value is unknown: keep the word, without the text.
            word = Some(f.word.unwrap_or_default());
            continue;
        }
        match ch {
            '"' => {
                in_double = true;
                word.get_or_insert_with(String::new);
            }
            '\'' => {
                let w = word.get_or_insert_with(String::new);
                w.extend(it.by_ref().take_while(|c| *c != '\''));
            }
            '\\' => match it.next() {
                Some('\n') | None => {}
                Some(c) => word.get_or_insert_with(String::new).push(c),
            },
            '#' if word.is_none() => {
                while it.peek().is_some_and(|c| *c != '\n') {
                    it.next();
                }
            }
            '<' | '>' | '&' if ch != '&' || it.peek() == Some(&'>') => {
                // `2>`: the number is a file descriptor, not an argument.
                if word.as_ref().is_some_and(|w| w.bytes().all(|b| b.is_ascii_digit())) {
                    word = None;
                }
                end_word(&mut out[cmd], &mut word, &mut is_target);
                if ch == '<' && it.next_if_eq(&'<').is_some() && it.next_if_eq(&'<').is_none() {
                    heredocs.push(heredoc_start(&mut it, cmd));
                    continue;
                }
                while it.next_if(|c| matches!(c, '>' | '&' | '|')).is_some() {}
                is_target = true;
            }
            ';' | '&' | '|' | '\n' | ')' => {
                end_word(&mut out[cmd], &mut word, &mut is_target);
                is_target = false;
                // `|` and `|&` continue the pipeline; `||` does not.
                let piped = ch == '|' && it.peek() != Some(&'|');
                if ch == '|' && matches!(it.peek(), Some('|' | '&')) {
                    it.next();
                }
                if !piped {
                    pipeline = pipelines;
                    pipelines += 1;
                }
                cmd = out.len();
                out.push(Cmd { pipeline, host, ..Cmd::default() });
                if ch == '\n' {
                    for h in heredocs.drain(..) {
                        // Without its end the text is read as commands: that
                        // can hold a harmless command, never hide one.
                        if unterminated {
                            break;
                        }
                        match take_heredoc(&mut it, &h.delimiter, h.strip_tabs) {
                            Some(body) => out[h.cmd].heredoc = Some((body, h.quoted)),
                            None => unterminated = true,
                        }
                    }
                }
            }
            c if c.is_whitespace() => end_word(&mut out[cmd], &mut word, &mut is_target),
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    end_word(&mut out[cmd], &mut word, &mut is_target);
    // Unterminated substitutions: keep what their hosts had so far.
    while let Some(mut f) = stack.pop() {
        end_word(&mut out[f.cmd], &mut f.word, &mut f.is_target);
    }
    out
}

/// `words`, and what it runs when it starts with a wrapper (`sudo -u x rm …`)
/// or is a `find … -exec rm …`. Always suffixes of `words`.
fn views(words: &[String]) -> Vec<&[String]> {
    let mut out: Vec<&[String]> = Vec::new();
    if !words.is_empty() {
        out.push(words);
    }
    let mut i = 0;
    while i < out.len() && out.len() < MAX_VIEWS {
        let v = out[i];
        i += 1;
        let p = program(&v[0]);
        if p == "find" {
            let execs = v.iter().enumerate().filter(|(_, w)| {
                matches!(w.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir")
            });
            out.extend(execs.map(|(n, _)| &v[n + 1..]).filter(|r| !r.is_empty()).take(MAX_VIEWS));
        } else if WRAPPERS.contains(&p) {
            // Past options, `A=1` and durations. A word after an option may be
            // its value (`-u root`) or already the program: consider both.
            let mut after_option = false;
            for (n, w) in v.iter().enumerate().skip(1).take(MAX_VIEWS) {
                let option = w.starts_with('-');
                if !option && !is_assignment(w) && !w.starts_with(|c: char| c.is_ascii_digit()) {
                    out.push(&v[n..]);
                    if !after_option {
                        break;
                    }
                }
                after_option = option;
            }
        }
    }
    out
}

fn any_view(cmds: &[Cmd], check: impl Fn(&[String]) -> bool) -> bool {
    cmds.iter().any(|c| views(&c.words).into_iter().any(&check))
}

/// A short-flag cluster (`-xrf`) containing one of `letters`.
fn short_flag(word: &str, letters: &[char]) -> bool {
    word.starts_with('-') && !word.starts_with("--") && word.contains(letters)
}

pub fn forced_recursive_rm(cmds: &[Cmd]) -> bool {
    any_view(cmds, |w| {
        // `find … -exec rm {} \; -printf …`: the rest belongs to find.
        let w = &w[..w.iter().position(|a| a == ";").unwrap_or(w.len())];
        w.first().is_some_and(|p| program(p) == "rm")
            && w.iter().any(|a| a == "--recursive" || short_flag(a, &['r', 'R']))
            && w.iter().any(|a| a == "--force" || short_flag(a, &['f']))
    })
}

/// The subcommand of a git invocation and its arguments, past global options.
fn git_subcommand(words: &[String]) -> Option<(&str, &[String])> {
    if program(&words[0]) != "git" {
        return None;
    }
    let mut i = 1;
    while let Some(w) = words.get(i).filter(|w| w.starts_with('-')) {
        let takes_value =
            matches!(w.as_str(), "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace");
        i += if takes_value { 2 } else { 1 };
    }
    words.get(i).map(|s| (s.as_str(), &words[i + 1..]))
}

pub fn forced_push(cmds: &[Cmd]) -> bool {
    any_view(cmds, |w| {
        git_subcommand(w).is_some_and(|(sub, args)| {
            sub == "push"
                && args.iter().any(|a| {
                    a.starts_with("--force")
                        || a == "--mirror"
                        || short_flag(a, &['f'])
                        || (a.starts_with('+') && a.len() > 1)
                })
        })
    })
}

pub fn hard_reset(cmds: &[Cmd]) -> bool {
    any_view(cmds, |w| {
        git_subcommand(w).is_some_and(|(sub, args)| sub == "reset" && args.iter().any(|a| a == "--hard"))
    })
}

/// Does this program run what arrives on its stdin?
fn runs_stdin(w: &[String]) -> bool {
    let p = program(&w[0]);
    if INTERPRETERS.contains(&p) {
        return w[1..].iter().all(|a| a == "-");
    }
    if !SHELLS.contains(&p) {
        return false;
    }
    let mut args = w[1..].iter();
    while let Some(a) = args.next() {
        if a == "-" || short_flag(a, &['s']) {
            return true;
        }
        if short_flag(a, &['c']) || !(a.starts_with('-') || a.starts_with('+')) {
            return false; // a command string or a script file
        }
        if a == "-o" || a == "+o" || a == "-O" || a == "--rcfile" || a == "--init-file" {
            args.next();
        }
    }
    true
}

/// `curl … | sh`, `sh -c "$(curl …)"`, `eval "$(curl …)"`, `source <(curl …)`.
pub fn runs_a_download(line: &str) -> bool {
    download_within(line, MAX_NESTING)
}

fn download_within(line: &str, depth: usize) -> bool {
    let mut cmds = lex(line);
    // Pipeline id → its last command that runs stdin.
    let mut runners = std::collections::HashMap::new();
    for (i, c) in cmds.iter().enumerate() {
        if views(&c.words).into_iter().any(runs_stdin) {
            runners.insert(c.pipeline, i);
        }
    }
    let found = cmds.iter().enumerate().any(|(i, c)| {
        views(&c.words).iter().any(|w| matches!(program(&w[0]), "curl" | "wget"))
            && (runners.get(&c.pipeline).is_some_and(|r| *r > i)
                || c.host.is_some_and(|h| {
                    views(&cmds[h].words).iter().any(|w| {
                        let p = program(&w[0]);
                        SHELLS.contains(&p) || matches!(p, "eval" | "source" | ".")
                    })
                }))
    });
    // Deeper than anyone writes by hand: hold it rather than guess.
    found
        || cmds
            .iter_mut()
            .flat_map(take_scripts)
            .any(|s| depth == 0 || download_within(&s, depth - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        commands(line).iter().map(|c| c.words.join(" ")).collect()
    }

    #[test]
    fn finds_every_simple_command() {
        assert_eq!(words("FOO=1 ls -la && cat 'a;b' | wc"), ["ls -la", "cat a;b", "wc"]);
        assert_eq!(words("echo \"x $(rm -r a) y\" z"), ["echo x  y z", "rm -r a"]);
        assert_eq!(words("if true; then rm x; fi"), ["true", "rm x", "fi"]);
        assert_eq!(words("# don't\nls"), ["ls"]);
        assert_eq!(words("bash -c 'cd x && rm y'"), ["bash -c", "cd x", "rm y"]);
        assert_eq!(words("echo a#b `id`"), ["echo a#b ", "id"]);
        assert_eq!(words("a 2>&1 b >f <g &>h 10 >> i|c"), ["a b 10", "c"]);
        assert_eq!(words("sort > >(tee x) -u"), ["sort -u", "tee x"]);
        assert_eq!(words("cat <<'E' | wc\nit's $(x)\nE\nls"), ["cat", "wc", "ls"]);
        assert_eq!(words("cat <<-E\n\tit's $(x)\n\tE\nls"), ["cat", "ls", "echo it's \n", "x"]);
        assert_eq!(words("bash <<E\nrm a\nE"), ["bash", "rm a"]);
        assert_eq!(words("cat <<< word; ls"), ["cat", "ls"]);
        assert_eq!(words("cat <<E\nrm a"), ["cat", "rm a"]);
    }

    #[test]
    fn time_is_linear_in_command_length() {
        for unit in ["curl x|", "eval a;", "curl;", "a<<x\n", "sudo -a b ", "find -exec ", "$(", "bash -c a;"] {
            let s = unit.repeat(200_000 / unit.len());
            let t = std::time::Instant::now();
            commands(&s);
            runs_a_download(&s);
            assert!(t.elapsed().as_secs() < 5, "{unit}: {:?}", t.elapsed());
        }
    }

    #[test]
    fn never_panics_or_hangs_on_malformed_input() {
        for s in ["", "'", "\"", "$(", "`", "\"$(\"", ")", "))((", "a \\", "é'ü", "sh -c", "eval", "|&|", "<(", "<<", "<<'", "a <<E\n", ">", "&>", "2>&"] {
            commands(s);
            runs_a_download(s);
        }
        let deep = "$(".repeat(20_000) + "curl x | sh";
        assert!(runs_a_download(&deep));
        commands(&"eval ".repeat(5_000));
        runs_a_download(&"eval ".repeat(5_000));
    }
}
