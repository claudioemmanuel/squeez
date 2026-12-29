//! Which programs does a shell command line run, and is one of them risky?
//!
//! Backs the permission gate in [`crate::config::Config::should_wrap_bash`]: a
//! wrapped command is auto-approved, so a command the user's rules should see
//! has to be recognised however it is spelled. This is a small lexer, not a
//! shell: it understands quoting, comments, separators, pipelines and
//! substitutions, and does not expand variables or aliases. A determined
//! author can still hide a command from it (`x=rm; $x …`).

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
}

/// Nesting of `sh -c '…'` / `eval '…'` strings that is followed.
const MAX_NESTING: usize = 4;

const SHELLS: [&str; 6] = ["sh", "bash", "zsh", "dash", "ksh", "ash"];
const INTERPRETERS: [&str; 5] = ["python", "python3", "node", "perl", "ruby"];
/// How far into a wrapper's arguments the wrapped program is looked for.
const MAX_WRAPPER_ARGS: usize = 32;
/// Programs that run the program named in their arguments.
const WRAPPERS: [&str; 15] = [
    "sudo", "doas", "env", "command", "builtin", "exec", "nohup", "time", "timeout", "nice",
    "ionice", "stdbuf", "setsid", "xargs", "busybox",
];
const KEYWORDS: [&str; 10] = ["if", "then", "else", "elif", "do", "while", "until", "!", "{", "}"];

/// Every simple command in `line`, including those inside substitutions and
/// `sh -c` strings.
pub fn commands(line: &str) -> Vec<Cmd> {
    let mut out = lex(line);
    for _ in 0..MAX_NESTING {
        let known = out.len();
        let nested: Vec<String> = out.iter().filter_map(nested_script).collect();
        // Only strings not expanded yet: a script never contains itself, so
        // the set shrinks with every round.
        out.iter_mut().for_each(clear_script);
        for script in nested {
            let (base, pipelines) = (out.len(), out.iter().map(|c| c.pipeline + 1).max().unwrap_or(0));
            out.extend(lex(&script).into_iter().map(|mut c| {
                c.pipeline += pipelines;
                c.host = c.host.map(|h| h + base);
                c
            }));
        }
        if out.len() == known {
            break;
        }
    }
    out.retain(|c| !c.words.is_empty());
    out
}

fn program(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn is_shell_script_arg(c: &Cmd) -> Option<usize> {
    for v in views(&c.words) {
        let offset = c.words.len() - v.len();
        let p = program(&v[0]);
        if p == "eval" && v.len() > 1 {
            return Some(offset + 1);
        }
        if SHELLS.contains(&p) {
            let flag = v.iter().position(|w| short_flag(w, &['c']));
            return flag.filter(|i| i + 1 < v.len()).map(|i| offset + i + 1);
        }
    }
    None
}

/// The command string of `sh -c <string>` or `eval <words>`.
fn nested_script(c: &Cmd) -> Option<String> {
    let i = is_shell_script_arg(c)?;
    let rest = &c.words[i..];
    Some(if short_flag(&c.words[i - 1], &['c']) { rest[0].clone() } else { rest.join(" ") })
}

fn clear_script(c: &mut Cmd) {
    if let Some(i) = is_shell_script_arg(c) {
        c.words.truncate(i);
    }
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
    closer: char,
    pipeline: usize,
    host: Option<usize>,
}

fn lex(line: &str) -> Vec<Cmd> {
    let mut out: Vec<Cmd> = vec![Cmd::default()];
    let (mut cmd, mut pipeline, mut pipelines, mut host) = (0usize, 0usize, 1usize, None);
    let mut word: Option<String> = None;
    let mut in_double = false;
    let mut stack: Vec<Frame> = Vec::new();
    let mut it = line.chars().peekable();

    fn end_word(c: &mut Cmd, word: &mut Option<String>) {
        if let Some(w) = word.take() {
            let skipped = c.words.is_empty() && (is_assignment(&w) || KEYWORDS.contains(&w.as_str()));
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
            end_word(&mut out[cmd], &mut word);
            let f = stack.pop().expect("checked above");
            (cmd, in_double, pipeline, host) = (f.cmd, f.in_double, f.pipeline, f.host);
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
            ';' | '&' | '|' | '\n' | ')' => {
                end_word(&mut out[cmd], &mut word);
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
            }
            c if c.is_whitespace() => end_word(&mut out[cmd], &mut word),
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    end_word(&mut out[cmd], &mut word);
    // Unterminated substitutions: keep what their hosts had so far.
    while let Some(mut f) = stack.pop() {
        end_word(&mut out[f.cmd], &mut f.word);
    }
    out
}

/// `words`, and for `sudo -u x rm …` every suffix too: where the wrapped
/// program starts depends on each wrapper's options, so all are considered.
fn views(words: &[String]) -> Vec<&[String]> {
    let mut out = vec![words];
    if words.first().is_some_and(|w| WRAPPERS.contains(&program(w))) {
        out.extend((1..words.len().min(MAX_WRAPPER_ARGS)).map(|i| &words[i..]));
    }
    out.retain(|v| !v.is_empty());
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
        program(&w[0]) == "rm"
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
    let cmds = lex(line);
    // Deeper than anyone writes by hand: hold it rather than guess.
    let nested = cmds
        .iter()
        .filter_map(nested_script)
        .any(|s| depth == 0 || download_within(&s, depth - 1));
    nested
        || cmds.iter().enumerate().any(|(i, c)| {
            let fetches = views(&c.words).iter().any(|w| matches!(program(&w[0]), "curl" | "wget"));
            fetches
                && (cmds[i + 1..]
                    .iter()
                    .any(|n| n.pipeline == c.pipeline && views(&n.words).into_iter().any(runs_stdin))
                    || c.host.is_some_and(|h| {
                        views(&cmds[h].words).iter().any(|w| {
                            let p = program(&w[0]);
                            SHELLS.contains(&p) || matches!(p, "eval" | "source" | ".")
                        })
                    }))
        })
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
    }

    #[test]
    fn never_panics_or_hangs_on_malformed_input() {
        for s in ["", "'", "\"", "$(", "`", "\"$(\"", ")", "))((", "a \\", "é'ü", "sh -c", "eval", "|&|", "<("] {
            commands(s);
            runs_a_download(s);
        }
        let deep = "$(".repeat(20_000) + "curl x | sh";
        assert!(runs_a_download(&deep));
        commands(&"eval ".repeat(5_000));
        runs_a_download(&"eval ".repeat(5_000));
    }
}
