use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use dornguard_config::Ignore;
use dornguard_core::{EngineName, Outcome, Scope, SourceLanguage};

use html5ever::tokenizer::states::RawKind::{Rawtext, Rcdata, ScriptData};
use html5ever::tokenizer::{BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer};

use crate::baseline::Baseline;

pub fn apply(root: &Path, config: &[Ignore], active_rules: &BTreeSet<&str>, outcome: &mut Outcome) {
    outcome.diagnostics.sort();
    outcome.diagnostics.dedup();
    let mut files = BTreeMap::new();
    let mut used_entries = vec![false; config.len()];
    let mut used_comments = BTreeSet::new();
    outcome.diagnostics.retain(|diagnostic| {
        let Some(path) = diagnostic.path.as_deref().map(Path::new) else {
            return true;
        };
        let mut ignored = false;
        for (entry, used) in config.iter().zip(&mut used_entries) {
            if entry.matches_path(path, &diagnostic.rule_id) {
                *used = true;
                ignored = true;
            }
        }
        if ignored {
            outcome.suppressed_count += 1;
            return false;
        }
        let Some(line) = diagnostic.line else {
            return true;
        };
        let language = SourceLanguage::of(path);
        if !matches!(
            diagnostic.engine,
            EngineName::Semgrep
                | EngineName::Pmd
                | EngineName::Eslint
                | EngineName::GoVet
                | EngineName::Builtin
        ) || !language.is_some_and(supports_comments)
        {
            return true;
        }
        let directives = files
            .entry(path.to_path_buf())
            .or_insert_with(|| read_directives(&root.join(path)));
        let line = line as usize;
        if directives.get(&line) != Some(&diagnostic.rule_id) {
            return true;
        }
        directives.remove(&line);
        used_comments.insert((path.to_path_buf(), line));
        outcome.suppressed_count += 1;
        false
    });
    let unmatched_fingerprints = Baseline::from_config(config).apply(outcome);
    let complete_full_scan = matches!(outcome.scope, Scope::Full)
        && outcome.failures.is_empty()
        && outcome.analysis_warnings.is_empty();
    if !complete_full_scan {
        return;
    }
    // A path-only exception is a deliberate exclusion that may never match a
    // finding. Entries that name a rule are expected to suppress something.
    let mut unused = config
        .iter()
        .zip(&used_entries)
        .filter(|(entry, used)| !**used && entry.is_path_rule_exception())
        .map(|(entry, _)| format!("ignore entry for {}", entry.describe()))
        .collect::<Vec<_>>();
    unused.extend(
        unmatched_fingerprints
            .into_iter()
            .filter(|(rule, _)| active_rules.contains(rule.as_str()))
            .map(|(rule, path)| format!("ignore entry for {rule} in {path}")),
    );
    for path in outcome
        .scanned_files
        .iter()
        .filter(|path| SourceLanguage::of(path).is_some_and(supports_comments))
        .cloned()
        .collect::<Vec<_>>()
    {
        for (line, rule) in read_directives(&root.join(&path)) {
            // A directive sits on the line before the finding it exempts.
            if active_rules.contains(rule.as_str())
                && !used_comments.contains(&(path.clone(), line))
            {
                unused.push(format!(
                    "comment for {rule} at {}:{}",
                    path.display(),
                    line - 1
                ));
            }
        }
    }
    if !unused.is_empty() {
        unused.sort();
        let shown = unused
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ");
        let more = unused.len().saturating_sub(5);
        outcome.analysis_notes.insert(format!(
            "{} suppressions matched no finding in this full scan and may be obsolete: {shown}{}. Remove them once the code no longer needs them.",
            unused.len(),
            if more > 0 { format!(" (and {more} more)") } else { String::new() }
        ));
    }
}

/// Languages whose findings a `dornguard-ignore` comment can exempt. Rust uses
/// `#[allow]`, and JSP findings need an `ignore` entry.
pub(crate) const COMMENT_LANGUAGES: [SourceLanguage; 7] = [
    SourceLanguage::Java,
    SourceLanguage::Kotlin,
    SourceLanguage::Html,
    SourceLanguage::Template,
    SourceLanguage::Javascript,
    SourceLanguage::Typescript,
    SourceLanguage::Go,
];

fn supports_comments(language: SourceLanguage) -> bool {
    COMMENT_LANGUAGES.contains(&language)
}

fn read_directives(path: &Path) -> BTreeMap<usize, String> {
    let Ok(source) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let mut directives = BTreeMap::new();
    if !source.contains("dornguard-ignore") {
        return directives;
    }
    let Some(language) = SourceLanguage::of(path) else {
        return directives;
    };
    if matches!(language, SourceLanguage::Html | SourceLanguage::Template) {
        return html_directives(&source);
    }
    let mut lexer = Lexer::new(language);
    for (index, line) in source.lines().enumerate() {
        if lexer.in_code()
            && let Some(rule) = line
                .trim_start()
                .strip_prefix("//")
                .and_then(directive_rule)
        {
            directives.insert(index + 2, rule.to_owned());
        }
        lexer.read_line(line.as_bytes());
    }
    directives
}

fn directive_rule(comment: &str) -> Option<&str> {
    let comment = comment.trim_start();
    let (directive, rest) = comment.split_once(char::is_whitespace)?;
    if directive != "dornguard-ignore" {
        return None;
    }
    let (rule, rest) = rest.trim_start().split_once(char::is_whitespace)?;
    let (separator, reason) = rest.trim_start().split_once(char::is_whitespace)?;
    (matches!(separator, "--" | "—") && !reason.trim().is_empty()).then_some(rule)
}

fn html_directives(source: &str) -> BTreeMap<usize, String> {
    struct DirectiveSink<'a> {
        lines: Vec<&'a str>,
        directives: RefCell<BTreeMap<usize, String>>,
    }

    impl TokenSink for DirectiveSink<'_> {
        type Handle = ();

        fn process_token(&self, token: Token, line: u64) -> TokenSinkResult<()> {
            match token {
                Token::CommentToken(comment) => {
                    let line = line as usize;
                    if let Some(raw) = self.lines.get(line.saturating_sub(1))
                        && raw
                            .trim()
                            .strip_prefix("<!--")
                            .and_then(|text| text.strip_suffix("-->"))
                            == Some(comment.as_ref())
                        && let Some(rule) = directive_rule(&comment)
                    {
                        self.directives
                            .borrow_mut()
                            .insert(line + 1, rule.to_owned());
                    }
                }
                Token::TagToken(tag) if tag.kind == TagKind::StartTag => {
                    return match tag.name.as_ref() {
                        "script" => TokenSinkResult::RawData(ScriptData),
                        "style" | "iframe" | "xmp" | "noembed" | "noframes" => {
                            TokenSinkResult::RawData(Rawtext)
                        }
                        "textarea" | "title" => TokenSinkResult::RawData(Rcdata),
                        "plaintext" => TokenSinkResult::Plaintext,
                        _ => TokenSinkResult::Continue,
                    };
                }
                _ => {}
            }
            TokenSinkResult::Continue
        }
    }

    let tokenizer = Tokenizer::new(
        DirectiveSink {
            lines: source.lines().collect(),
            directives: RefCell::default(),
        },
        Default::default(),
    );
    let input = BufferQueue::default();
    input.push_back(source.into());
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    tokenizer.sink.directives.into_inner()
}

/// What the current position is inside of, outside plain code.
#[derive(Clone, Copy, PartialEq)]
enum Context {
    BlockComment,
    /// A string that can span lines, up to this delimiter.
    Multiline(&'static [u8]),
    /// `${...}` in a multiline string, with the number of braces open inside it.
    Interpolation(usize),
}

/// Tracks comments and strings that span lines, to tell a comment line from text that
/// only looks like one.
struct Lexer {
    language: SourceLanguage,
    contexts: Vec<Context>,
}

impl Lexer {
    fn new(language: SourceLanguage) -> Self {
        Self {
            language,
            contexts: Vec::new(),
        }
    }

    fn in_code(&self) -> bool {
        matches!(self.contexts.last(), None | Some(Context::Interpolation(_)))
    }

    fn multiline_delimiter(&self) -> &'static [u8] {
        match self.language {
            SourceLanguage::Javascript | SourceLanguage::Typescript | SourceLanguage::Go => b"`",
            _ => b"\"\"\"",
        }
    }

    fn read_line(&mut self, line: &[u8]) {
        let script = matches!(
            self.language,
            SourceLanguage::Javascript | SourceLanguage::Typescript
        );
        let kotlin = self.language == SourceLanguage::Kotlin;
        // Go raw strings and Kotlin raw strings have no escapes.
        let escapes = script || self.language == SourceLanguage::Java;
        let delimiter = self.multiline_delimiter();
        let mut at = 0;
        while at < line.len() {
            let rest = &line[at..];
            at += match self.contexts.last_mut() {
                Some(Context::BlockComment) if rest.starts_with(b"*/") => {
                    self.contexts.pop();
                    2
                }
                Some(Context::BlockComment) if kotlin && rest.starts_with(b"/*") => {
                    self.contexts.push(Context::BlockComment);
                    2
                }
                Some(Context::BlockComment) => 1,
                Some(Context::Multiline(end)) if rest.starts_with(end) => {
                    let length = end.len();
                    self.contexts.pop();
                    length
                }
                Some(Context::Multiline(_)) if escapes && rest[0] == b'\\' => 2,
                Some(Context::Multiline(_)) if (script || kotlin) && rest.starts_with(b"${") => {
                    self.contexts.push(Context::Interpolation(0));
                    2
                }
                Some(Context::Multiline(_)) => 1,
                Some(Context::Interpolation(0)) if rest[0] == b'}' => {
                    self.contexts.pop();
                    1
                }
                Some(Context::Interpolation(depth)) if rest[0] == b'}' => {
                    *depth -= 1;
                    1
                }
                Some(Context::Interpolation(depth)) if rest[0] == b'{' => {
                    *depth += 1;
                    1
                }
                None | Some(Context::Interpolation(_)) => {
                    if rest.starts_with(b"//") {
                        return;
                    } else if rest.starts_with(b"/*") {
                        self.contexts.push(Context::BlockComment);
                        2
                    } else if rest.starts_with(delimiter) {
                        self.contexts.push(Context::Multiline(delimiter));
                        delimiter.len()
                    } else if matches!(rest[0], b'"' | b'\'') {
                        quoted_length(rest)
                    } else if script && rest[0] == b'/' && starts_regex(&line[..at]) {
                        regex_length(rest)
                    } else {
                        1
                    }
                }
            };
        }
    }
}

/// The length of a quoted literal, which ends with its line at the latest.
fn quoted_length(text: &[u8]) -> usize {
    let mut at = 1;
    while at < text.len() {
        match text[at] {
            b'\\' => at += 2,
            byte if byte == text[0] => return at + 1,
            _ => at += 1,
        }
    }
    text.len()
}

/// Whether a `/` after `before` starts a regular expression rather than a division.
fn starts_regex(before: &[u8]) -> bool {
    let before = before.trim_ascii_end();
    before
        .last()
        .is_none_or(|byte| b"(,=:[!&|?{;+-*%~^>".contains(byte))
        || [&b"return"[..], b"typeof", b"case"]
            .iter()
            .any(|word| before.ends_with(word))
}

/// The length of a regular expression literal, or 1 if none ends on this line.
fn regex_length(text: &[u8]) -> usize {
    let mut class = false;
    let mut at = 1;
    while at < text.len() {
        match text[at] {
            b'\\' => at += 1,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => return at + 1,
            _ => {}
        }
        at += 1;
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_standalone_java_comments_with_a_reason_produce_directives() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("Example.java");
        fs::write(
            &path,
            r#"/*
 // dornguard-ignore java.stdout-usage -- Block comment
*/
String text = """
 // dornguard-ignore java.stdout-usage -- Text block
""";
String escaped = "\"/*";
print(); // dornguard-ignore java.stdout-usage -- Trailing comment
// dornguard-ignore java.stdout-usage --
// dornguard-ignore java.stdout-usage — Actual directive -- with detail
System.out.println(result);
"#,
        )
        .unwrap();
        assert_eq!(
            read_directives(&path),
            BTreeMap::from([(11, "java.stdout-usage".to_owned())])
        );
        assert_eq!(
            directive_rule(" dornguard-ignore java.stdout-usage --   "),
            None
        );
    }

    fn directive_lines(name: &str, source: &str) -> Vec<usize> {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join(name);
        fs::write(&path, source).unwrap();
        // A directive exempts the line after it.
        read_directives(&path).keys().map(|line| line - 1).collect()
    }

    const DIRECTIVE: &str = "// dornguard-ignore some.rule -- Reviewed";

    #[test]
    fn kotlin_directives_skip_nested_comments_and_raw_strings() {
        let source = format!(
            "/* /* nested */\n{DIRECTIVE}\n*/\nval a = \"\"\"\n{DIRECTIVE}\n\\\"\"\"\n{DIRECTIVE}\nval b = \"\"\"${{f(\"\"\"x\"\"\")}}\n{DIRECTIVE}\n\"\"\"\n{DIRECTIVE}\n"
        );
        assert_eq!(directive_lines("A.kt", &source), [7, 11]);
    }

    #[test]
    fn script_directives_skip_templates_and_regular_expressions() {
        let source = format!(
            "const t = `a ${{x ? `b//` : {{}}}}\n{DIRECTIVE}\n`;\nconst r = /[/`]\"/.test(s) || a / b;\n{DIRECTIVE}\nconst g = s.match(/\\/*`/);\n{DIRECTIVE}\nconst e = `\\``;\n  {DIRECTIVE}\n"
        );
        for name in ["a.js", "a.ts", "a.tsx"] {
            assert_eq!(directive_lines(name, &source), [5, 7, 9], "{name}");
        }
    }

    #[test]
    fn go_directives_skip_raw_strings_without_escapes() {
        let source =
            format!("var a = `\n{DIRECTIVE}\n\\`\n{DIRECTIVE}\nvar b = '`'\n{DIRECTIVE}\n");
        assert_eq!(directive_lines("a.go", &source), [4, 6]);
    }

    #[test]
    fn rust_and_jsp_have_no_comment_directives() {
        assert!(!supports_comments(SourceLanguage::Rust));
        assert!(!supports_comments(SourceLanguage::Jsp));
    }

    fn scan_with_directive(rule: &str, active: &[&str]) -> Outcome {
        let project = tempfile::tempdir().unwrap();
        fs::write(
            project.path().join("Example.java"),
            format!("// dornguard-ignore {rule} -- Reviewed\nint x;\n"),
        )
        .unwrap();
        let mut outcome = Outcome {
            scope: Scope::Full,
            ..Outcome::default()
        };
        outcome.scanned_files.insert("Example.java".into());
        let active = active.iter().copied().collect();
        apply(project.path(), &[], &active, &mut outcome);
        outcome
    }

    #[test]
    fn unused_comment_for_an_active_rule_is_reported_as_obsolete() {
        let outcome = scan_with_directive("java.stdout-usage", &["java.stdout-usage"]);
        assert!(
            outcome
                .analysis_notes
                .iter()
                .any(|note| note.contains("comment for java.stdout-usage")),
            "{:?}",
            outcome.analysis_notes
        );
    }

    #[test]
    fn unused_comment_for_an_inactive_rule_is_not_reported() {
        let outcome = scan_with_directive("java.stdout-usage", &["architecture.package-cycle"]);
        assert!(
            outcome.analysis_notes.is_empty(),
            "{:?}",
            outcome.analysis_notes
        );
    }
}
