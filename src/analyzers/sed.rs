//! `sed`: reads its file operands and prints. Its script is parsed command by command: a script
//! that only prints passes, and one that reads or writes a file (`r`, `R`, `w`, `W`, the `w` flag
//! of `s`) or runs a command (`e`, the `e` flag of `s`) is refused, as are `-i`, which edits files
//! in place, and a script read from a file.

use super::opts::{Grammar, flag, parse, value};
use super::path::resolve;
use super::verdict::{Analysis, Outcome, Refusal};

const SED: Grammar = Grammar {
    opts: &[
        flag(&["-n", "--quiet", "--silent"], "x"),
        flag(&["-E", "-r", "--regexp-extended"], "x"),
        flag(&["-s", "--separate"], "x"),
        flag(&["-z", "--null-data"], "x"),
        flag(&["-u", "--unbuffered"], "x"),
        flag(&["--posix"], "x"),
        flag(&["--debug"], "x"),
        flag(&["--sandbox"], "x"),
        value(&["-e", "--expression"], "script"),
        value(&["-l", "--line-length"], "x"),
    ],
    permute: false,
    numeric: None,
    refused: &[
        ("-i", "edits files in place"),
        ("--in-place", "edits files in place"),
        ("-f", "reads its script from a file"),
        ("--file", "reads its script from a file"),
        ("-b", "is GNU's binary flag but not every sed's"),
        ("--follow-symlinks", "only matters for an in-place edit"),
    ],
};

/// `sed`: reads each file operand. The script is `-e`'s values, or else the first operand.
pub fn sed(args: &[String], cwd: &str) -> Outcome {
    let parsed = parse(args, &SED)?;
    let mut scripts: Vec<&str> = parsed.values("script").collect();
    let mut operands = parsed.operands.as_slice();
    if scripts.is_empty() {
        let (script, rest) = operands
            .split_first()
            .ok_or_else(|| Refusal::new("`sed` with no script"))?;
        scripts.push(script);
        operands = rest;
    }
    for script in scripts {
        print_only(script)?;
    }
    let mut analysis = Analysis::none();
    for operand in operands.iter().filter(|o| *o != "-") {
        analysis.read(resolve(cwd, operand)?);
    }
    Ok(analysis)
}

/// Checks that `script` only prints: every command in it is one that reads no file, writes none
/// and runs nothing. A command, flag or address the parser doesn't know is refused.
pub fn print_only(script: &str) -> Result<(), Refusal> {
    let mut s = Script {
        chars: script.chars().collect(),
        at: 0,
    };
    loop {
        s.skip(|c| c.is_whitespace() || c == ';');
        let Some(c) = s.peek() else {
            return Ok(());
        };
        if c == '#' {
            s.skip_line();
            continue;
        }
        s.address()?;
        s.skip(|c| c == ' ' || c == '\t');
        if s.peek() == Some(',') {
            s.at += 1;
            s.skip(|c| c == ' ' || c == '\t');
            s.address_end()?;
        }
        s.skip(|c| c == ' ' || c == '\t');
        while s.peek() == Some('!') {
            s.at += 1;
            s.skip(|c| c == ' ' || c == '\t');
        }
        let command = s
            .next()
            .ok_or_else(|| Refusal::new("a `sed` address with no command"))?;
        match command {
            '{' | '}' | '=' | 'd' | 'D' | 'g' | 'G' | 'h' | 'H' | 'n' | 'N' | 'p' | 'P' | 'x'
            | 'z' | 'F' => {}
            'l' | 'L' | 'q' | 'Q' => s.skip(|c| c.is_ascii_digit() || c == ' ' || c == '\t'),
            ':' | 'b' | 't' | 'T' | 'v' => s.label(),
            'a' | 'i' | 'c' => s.text(),
            'y' => {
                let delimiter = s.delimiter()?;
                s.part(delimiter)?;
                s.part(delimiter)?;
            }
            's' => s.substitute()?,
            'r' | 'R' => return Err(Refusal::new(format!("`sed {command}` reads a file"))),
            'w' | 'W' => return Err(Refusal::new(format!("`sed {command}` writes a file"))),
            'e' => return Err(Refusal::new("`sed e` runs a command")),
            other => {
                return Err(Refusal::new(format!(
                    "`sed` command `{other}` is one the analyzer doesn't know"
                )));
            }
        }
    }
}

/// A `sed` script being read, one character at a time.
struct Script {
    chars: Vec<char>,
    at: usize,
}

impl Script {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }

    fn skip(&mut self, mut keep: impl FnMut(char) -> bool) {
        while self.peek().is_some_and(&mut keep) {
            self.at += 1;
        }
    }

    fn skip_line(&mut self) {
        self.skip(|c| c != '\n');
    }

    /// A first address: a line number, `first~step`, `$`, or a regex with its `I` and `M` flags;
    /// or none.
    fn address(&mut self) -> Result<(), Refusal> {
        match self.peek() {
            Some(c) if c.is_ascii_digit() => {
                self.skip(|c| c.is_ascii_digit());
                if self.peek() == Some('~') {
                    self.at += 1;
                    self.skip(|c| c.is_ascii_digit());
                }
            }
            Some('$') => self.at += 1,
            Some('/') => {
                self.at += 1;
                self.part('/')?;
                self.regex_flags();
            }
            Some('\\') => {
                self.at += 1;
                let delimiter = self.delimiter()?;
                self.part(delimiter)?;
                self.regex_flags();
            }
            _ => {}
        }
        Ok(())
    }

    /// A second address: as a first one, or `+N` or `~N`.
    fn address_end(&mut self) -> Result<(), Refusal> {
        if matches!(self.peek(), Some('+' | '~')) {
            self.at += 1;
            self.skip(|c| c.is_ascii_digit());
            return Ok(());
        }
        let start = self.at;
        self.address()?;
        if self.at == start {
            return Err(Refusal::new("a `sed` range with no second address"));
        }
        Ok(())
    }

    fn regex_flags(&mut self) {
        self.skip(|c| c == 'I' || c == 'M');
    }

    /// The delimiter of an `s`, a `y` or a `\cREGEXc` address: any character but a backslash or
    /// a newline.
    fn delimiter(&mut self) -> Result<char, Refusal> {
        match self.next() {
            Some(c) if c != '\\' && c != '\n' => Ok(c),
            _ => Err(Refusal::new("a `sed` delimiter the analyzer can't read")),
        }
    }

    /// The text up to the next unescaped `delimiter`, which it consumes. BSD sed reads a bracket
    /// expression whole, with the delimiter inside it as one more character, while GNU sed ends
    /// the part at the first delimiter, so a bracket expression is refused when it holds the
    /// delimiter, holds a newline or doesn't close: there the two readings differ, and the text
    /// after the part could be a command or a flag.
    fn part(&mut self, delimiter: char) -> Result<(), Refusal> {
        loop {
            match self.next() {
                None => {
                    return Err(Refusal::new(
                        "a `sed` regex or replacement that doesn't end",
                    ));
                }
                Some('\\') => {
                    self.next();
                }
                Some('[') => {
                    let inside = bracket(&self.chars[self.at..]).ok_or_else(|| {
                        Refusal::new("a `sed` bracket expression that doesn't close")
                    })?;
                    if inside.contains(&delimiter) || inside.contains(&'\n') {
                        return Err(Refusal::new(
                            "a `sed` bracket expression that holds the delimiter",
                        ));
                    }
                }
                Some(c) if c == delimiter => return Ok(()),
                Some(_) => {}
            }
        }
    }

    /// `s`: its delimiter, regex, replacement and flags. The `w` and `e` flags are refused.
    fn substitute(&mut self) -> Result<(), Refusal> {
        let delimiter = self.delimiter()?;
        self.part(delimiter)?;
        self.part(delimiter)?;
        while let Some(flag) = self.peek() {
            match flag {
                'g' | 'p' | 'i' | 'I' | 'm' | 'M' => self.at += 1,
                c if c.is_ascii_digit() => self.at += 1,
                'w' => return Err(Refusal::new("the `w` flag of `sed s` writes a file")),
                'e' => return Err(Refusal::new("the `e` flag of `sed s` runs a command")),
                c if c.is_whitespace() || c == ';' || c == '}' || c == '#' => return Ok(()),
                other => {
                    return Err(Refusal::new(format!(
                        "`sed s` flag `{other}` is one the analyzer doesn't know"
                    )));
                }
            }
        }
        Ok(())
    }

    /// A label, to the end of the line or a `;`.
    fn label(&mut self) {
        self.skip(|c| c != '\n' && c != ';');
    }

    /// The text of `a`, `i` or `c`: to the end of the line, and past each line that ends in an odd
    /// run of backslashes. An even run is escaped backslashes, so the text ends there and the next
    /// line is a command.
    fn text(&mut self) {
        loop {
            self.skip_line();
            let run = self.chars[..self.at]
                .iter()
                .rev()
                .take_while(|c| **c == '\\')
                .count();
            if run % 2 == 0 || self.next().is_none() {
                return;
            }
        }
    }
}

/// What a POSIX bracket expression holds, from just after its `[` to just before the `]` that
/// closes it, or `None` when none does. A `^` first, then a `]` first, is a member, and so is a
/// `]` inside `[:…:]`, `[.….]` or `[=…=]`; a backslash is an ordinary character.
fn bracket(chars: &[char]) -> Option<&[char]> {
    let mut at = usize::from(chars.first() == Some(&'^'));
    if chars.get(at) == Some(&']') {
        at += 1;
    }
    while let Some(&c) = chars.get(at) {
        match (c, chars.get(at + 1)) {
            (']', _) => return Some(&chars[..at]),
            ('[', Some(&kind @ (':' | '.' | '='))) => {
                let end = (at + 2..chars.len().saturating_sub(1))
                    .find(|&i| chars[i] == kind && chars[i + 1] == ']')?;
                at = end + 2;
            }
            _ => at += 1,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::print_only;

    #[test]
    fn a_script_that_only_prints_passes() {
        for script in [
            "p",
            "1,5p",
            "/foo/,/bar/!d",
            "s/a/b/g",
            "s|/usr|/opt|2p",
            "\\,x,p",
            "$!N;P;D",
            ":a;N;$!ba;s/\\n/ /g",
            "1~2p;10q",
            "y/abc/xyz/",
            "/x/{p;q}",
            "a\\\nhello",
            "a foo\\\nbar",
            "a foo\\\\\\\nw out",
            "s/[]a]/x/g",
            "s/[^]a]/x/g",
            "s/[[:alpha:]]/x/g",
            "s/[[:alpha:]_-]*/x/",
            "s|[/]|x|",
            "s/error/warn/",
            "5,+3p",
        ] {
            assert!(print_only(script).is_ok(), "{script:?}");
        }
    }

    #[test]
    fn a_script_that_reads_writes_or_runs_is_refused() {
        for script in [
            "w out",
            "1w out",
            "s/a/b/w out",
            "s/a/b/e",
            "e ls",
            "r /etc/passwd",
            "R x",
            "/x/W y",
            "p;w out",
            "s/a/b/gw out",
            "/a/{w out\n}",
            "s/[/]/x/w out",
            "s/[]/]/g;/w /tmp/p",
            "s/[^]/]/g;/w /tmp/p",
            "s/[[:alpha:]/]/g;/w /tmp/p",
            "s/[[:alpha:]/x/",
            "a foo\\\\\nw out",
            "i\\\nfoo\\\\\nw out",
            "k",
            "s/a/b",
            "1,p",
        ] {
            assert!(print_only(script).is_err(), "{script:?}");
        }
    }
}
