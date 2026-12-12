//! Cleaning up around applied clang-tidy fixes, like `clang-tidy --fix` does.
//!
//! Some clang-tidy fixes only delete an item from a list and leave its separator
//! behind. For example, `modernize-use-default-member-init` deletes the initializers
//! of `T() : a(0), b(1) {}` and leaves `T() : , {}`. `clang-tidy --fix` (and
//! `clang-apply-replacements`) clean up around the applied fixes with
//! `clang::format::cleanupAroundReplacements()`, which removes such separators.
//! This module does the same for the separators that clang-format's cleaner removes:
//!
//! | left | right | removed |
//! |------|-------|---------|
//! | `,` | `,` | the right `,` |
//! | `:` of a constructor's initializer list | `,` | the `,` |
//! | `(` | `,` | the `,` |
//! | `,` | `)` | the `,` |
//! | `,` in a constructor's initializer list | `{` | the `,` |
//! | `:` of a constructor's initializer list | `{` | the `:` |
//! | `:` of a constructor's initializer list | `=` | the `:` |
//!
//! Unlike clang-format, a separator is only removed next to an applied fix
//! (not anywhere on a line that a fix touched), and code in preprocessor directives
//! is left alone.

use std::ops::Range;

/// The kinds of tokens that matter to [`cleanup_traced()`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Comma,
    Colon,
    LParen,
    RParen,
    LBrace,
    RBrace,
    Equal,
    Semi,
    /// An identifier or keyword.
    Word,
    /// Anything else (numbers, literals, other punctuation, preprocessor directives).
    Other,
}

#[derive(Debug, Clone)]
struct Token {
    kind: Kind,
    span: Range<usize>,
}

/// Like [`cleanup_traced()`], without the removed separators.
#[cfg(test)]
fn cleanup(patched: Vec<u8>, edits: &[Range<usize>]) -> Vec<u8> {
    cleanup_traced(patched, edits).0
}

/// A separator that [`cleanup_traced()`] removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Removed {
    /// Where the separator was (a byte offset in the patched content).
    pub offset: usize,
    /// Where the other bytes (not whitespace) deleted with the separator were,
    /// eg. a comment between it and the next separator if that is deleted too.
    pub with: Vec<usize>,
    /// The indices (in the given `edits`) of the applied fixes next to it.
    pub edits: Range<usize>,
}

/// Remove the separators that the applied fixes left behind in `patched`.
///
/// `edits` are the byte ranges (in `patched`) of the applied fixes' replacement text,
/// sorted by their position; an empty range is where a fix deleted text.
///
/// Returns the cleaned content, and the separators that were removed.
pub(super) fn cleanup_traced(patched: Vec<u8>, edits: &[Range<usize>]) -> (Vec<u8>, Vec<Removed>) {
    if edits.is_empty() {
        return (patched, vec![]);
    }
    let tokens = tokenize(&patched);
    let mut deleted = vec![None; tokens.len()];
    let (all_tokens, content) = (&tokens, patched.as_slice());
    let is = |kind: Kind| move |i: usize| all_tokens[i].kind == kind;
    let colon = |i: usize| is_ctor_colon(all_tokens, content, i);
    let ctor_comma_at = |i: usize| {
        all_tokens[i].kind == Kind::Comma && is_in_ctor_initializers(all_tokens, content, i)
    };

    // the same rules, in the same order, as clang-format's `Cleaner`
    cleanup_pair(
        &tokens,
        &mut deleted,
        edits,
        is(Kind::Comma),
        is(Kind::Comma),
        false,
    );
    cleanup_pair(&tokens, &mut deleted, edits, colon, is(Kind::Comma), false);
    cleanup_pair(
        &tokens,
        &mut deleted,
        edits,
        is(Kind::LParen),
        is(Kind::Comma),
        false,
    );
    cleanup_pair(
        &tokens,
        &mut deleted,
        edits,
        is(Kind::Comma),
        is(Kind::RParen),
        true,
    );
    cleanup_pair(
        &tokens,
        &mut deleted,
        edits,
        ctor_comma_at,
        is(Kind::LBrace),
        true,
    );
    cleanup_pair(&tokens, &mut deleted, edits, colon, is(Kind::LBrace), true);
    cleanup_pair(&tokens, &mut deleted, edits, colon, is(Kind::Equal), true);

    let removed = deleted
        .iter()
        .zip(&tokens)
        .enumerate()
        .filter_map(|(index, (by, token))| {
            // adjacent deleted tokens are deleted at once (see below)
            let end = match deleted.get(index + 1) {
                Some(Some(_)) => tokens[index + 1].span.start,
                _ => token.span.end,
            };
            by.clone().map(|edits| Removed {
                offset: token.span.start,
                with: (token.span.end..end)
                    .filter(|at| !patched[*at].is_ascii_whitespace())
                    .collect(),
                edits,
            })
        })
        .collect::<Vec<_>>();
    if removed.is_empty() {
        return (patched, removed);
    }
    // like clang-format, delete adjacent tokens (and the space between them) at once
    let mut out = Vec::with_capacity(patched.len());
    let mut cursor = 0;
    let mut index = 0;
    while index < tokens.len() {
        if deleted[index].is_none() {
            index += 1;
            continue;
        }
        let start = tokens[index].span.start;
        while deleted.get(index + 1).is_some_and(Option::is_some) {
            index += 1;
        }
        out.extend_from_slice(&patched[cursor..start]);
        cursor = tokens[index].span.end;
        index += 1;
    }
    out.extend_from_slice(&patched[cursor..]);
    (out, removed)
}

/// Delete one token of each pair of adjacent (not deleted) tokens that match
/// `left` and `right`, if an applied fix touches the space between them.
///
/// `left` is checked last, so it can be a slower check.
///
/// If `delete_left` is false, the right token is deleted and the left token is
/// paired with the next token.
fn cleanup_pair(
    tokens: &[Token],
    deleted: &mut [Option<Range<usize>>],
    edits: &[Range<usize>],
    left: impl Fn(usize) -> bool,
    right: impl Fn(usize) -> bool,
    delete_left: bool,
) {
    let next = |deleted: &[Option<Range<usize>>], from: usize| {
        (from + 1..tokens.len()).find(|i| deleted[*i].is_none())
    };
    let Some(mut l) = (0..tokens.len()).find(|i| deleted[*i].is_none()) else {
        return;
    };
    while let Some(r) = next(deleted, l) {
        if right(r)
            && let Some(by) = touching_fixes(edits, tokens[l].span.end, tokens[r].span.start)
            && left(l)
        {
            if delete_left {
                deleted[l] = Some(by);
            } else {
                deleted[r] = Some(by);
                continue;
            }
        }
        l = r;
    }
}

/// Find the applied fixes that touch the space between `start` and `end`.
///
/// Returns their indices in `edits` (if any).
/// The `edits` do not overlap and are sorted by their position.
fn touching_fixes(edits: &[Range<usize>], start: usize, end: usize) -> Option<Range<usize>> {
    let first = edits.partition_point(|e| e.end < start);
    let count = edits[first..].iter().take_while(|e| e.start <= end).count();
    (count > 0).then_some(first..first + count)
}

/// Find the `(` that matches the `)` at `index`.
///
/// Balanced braces in between are skipped (eg. `int{0}` in `T(int x = int{0})`).
fn matching_open_paren(tokens: &[Token], index: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut braces = 0usize;
    for i in (0..=index).rev() {
        match tokens[i].kind {
            Kind::RBrace => braces += 1,
            Kind::LBrace => braces = braces.checked_sub(1)?,
            _ if braces > 0 => {}
            Kind::RParen => depth += 1,
            Kind::LParen => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            Kind::Semi => return None,
            _ => {}
        }
    }
    None
}

/// Is the token at `index` the `:` that starts a constructor's initializer list?
///
/// That is, a `:` after the `)` that closes a function's parameters,
/// or after a `noexcept` (or `noexcept(...)`, `throw(...)`) or a `requires` clause
/// that follows them.
fn is_ctor_colon(tokens: &[Token], content: &[u8], index: usize) -> bool {
    if tokens[index].kind != Kind::Colon || index == 0 {
        return false;
    }
    let is_word = |i: usize, word: &[u8]| {
        tokens[i].kind == Kind::Word && &content[tokens[i].span.clone()] == word
    };
    let mut prev = index - 1;
    // a function-try-block, eg. `T() try : a() {} catch (...) {}`
    if is_word(prev, b"try") {
        let Some(p) = prev.checked_sub(1) else {
            return false;
        };
        prev = p;
    }
    // a `requires` clause, eg. `T() requires (N > 0) : a() {}`, `T() requires C<U> : a() {}`
    // or `T() requires (N > 0) && C<U> : a() {}`
    if let Some(clause) = requires_clause(tokens, content, prev) {
        prev = clause - 1;
    }
    if is_word(prev, b"noexcept") {
        let Some(p) = prev.checked_sub(1) else {
            return false;
        };
        prev = p;
    } else if tokens[prev].kind == Kind::RParen
        && let Some(open) = matching_open_paren(tokens, prev)
        && open >= 2
        && (is_word(open - 1, b"noexcept") || is_word(open - 1, b"throw"))
    {
        prev = open - 2;
    }
    if tokens[prev].kind != Kind::RParen {
        return false;
    }
    // look at what precedes the matching `(`
    matching_open_paren(tokens, prev)
        .and_then(|open| open.checked_sub(1))
        .is_some_and(|name| {
            tokens[name].kind == Kind::Word
                && !matches!(
                    &content[tokens[name].span.clone()],
                    b"case"
                        | b"if"
                        | b"while"
                        | b"for"
                        | b"switch"
                        | b"return"
                        | b"sizeof"
                        | b"alignof"
                        | b"decltype"
                        | b"noexcept"
                )
                && name
                    .checked_sub(1)
                    .is_none_or(|before| may_precede_ctor_name(tokens, content, before))
                && !is_in_case_label(tokens, content, name)
                && !is_in_conditional(tokens, content, name)
        })
}

/// Find the `requires` of a function's trailing requires clause that ends at the
/// token at `end` (eg. `requires (N > 0) && C<U>` in `T() requires (N > 0) && C<U>`).
///
/// Parenthesized terms of the constraint are skipped. The clause must follow a
/// function's parameters (or its `noexcept`), so the `requires` of a template head
/// (eg. `template <class U> requires C<U> T(U u)`) is not one.
fn requires_clause(tokens: &[Token], content: &[u8], end: usize) -> Option<usize> {
    let mut i = end;
    loop {
        match tokens[i].kind {
            Kind::RParen => i = matching_open_paren(tokens, i)?,
            Kind::Semi | Kind::LBrace | Kind::RBrace | Kind::Colon | Kind::LParen => return None,
            Kind::Word if &content[tokens[i].span.clone()] == b"requires" => break,
            _ => {}
        }
        i = i.checked_sub(1)?;
    }
    let before = &tokens[i.checked_sub(1)?];
    (before.kind == Kind::RParen
        || (before.kind == Kind::Word && &content[before.span.clone()] == b"noexcept"))
        .then_some(i)
}

/// Is the token at `index` in a conditional expression's branch
/// (eg. `g` in `c ? p->g() : 0` or `string` in `c ? std::string() : s`)?
///
/// Looks back to the start of the statement for a `?`.
fn is_in_conditional(tokens: &[Token], content: &[u8], index: usize) -> bool {
    tokens[..index]
        .iter()
        .rev()
        .take_while(|t| !matches!(t.kind, Kind::Semi | Kind::LBrace | Kind::RBrace))
        .any(|t| t.kind == Kind::Other && &content[t.span.clone()] == b"?")
}

/// Is the token at `index` in the value of a `case` label (eg. `F` in `case F(1):`)?
///
/// That `:` ends the label, so it must stay even if a fix deletes the statement after it.
fn is_in_case_label(tokens: &[Token], content: &[u8], index: usize) -> bool {
    // the `:` of conditional expressions (`c ? a : b`) between `case` and `index`
    let mut open_colons = 0usize;
    for token in tokens[..index].iter().rev() {
        let text = &content[token.span.clone()];
        match token.kind {
            Kind::Semi | Kind::LBrace | Kind::RBrace => return false,
            Kind::Colon => open_colons += 1,
            Kind::Other if text == b"?" => open_colons = open_colons.saturating_sub(1),
            Kind::Other if text.starts_with(b"#") => return false,
            Kind::Word if text == b"case" => return open_colons == 0,
            _ => {}
        }
    }
    false
}

/// Can the token at `index` come right before a constructor's name?
///
/// This tells `S(int x) : a(x)` apart from the `:` in `c ? f(1) : g(2)`.
fn may_precede_ctor_name(tokens: &[Token], content: &[u8], index: usize) -> bool {
    let token = &tokens[index];
    match token.kind {
        Kind::Semi | Kind::LBrace | Kind::RBrace | Kind::Colon | Kind::Word => true,
        Kind::Other => {
            let text = &content[token.span.clone()];
            matches!(text, b"::" | b">" | b">>" | b"]") || text.starts_with(b"#")
        }
        // a specifier with arguments, eg. `explicit(true) S()` or `__attribute__((cold)) S()`
        // (not a cast, as in `c ? (int) f(1) : g(2)`)
        Kind::RParen => matching_open_paren(tokens, index)
            .and_then(|open| open.checked_sub(1))
            .is_some_and(|word| {
                tokens[word].kind == Kind::Word
                    && !matches!(
                        &content[tokens[word].span.clone()],
                        b"if"
                            | b"while"
                            | b"for"
                            | b"switch"
                            | b"return"
                            | b"case"
                            | b"new"
                            | b"sizeof"
                            | b"alignof"
                            | b"decltype"
                    )
            }),
        _ => false,
    }
}

/// Is the `,` at `index` a separator in a constructor's initializer list?
fn is_in_ctor_initializers(tokens: &[Token], content: &[u8], index: usize) -> bool {
    let mut depth = 0usize;
    for i in (0..index).rev() {
        match tokens[i].kind {
            Kind::RParen | Kind::RBrace => depth += 1,
            Kind::LParen | Kind::LBrace => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            Kind::Semi if depth == 0 => return false,
            Kind::Colon if depth == 0 => return is_ctor_colon(tokens, content, i),
            _ => {}
        }
    }
    false
}

/// Split C/C++ `content` into tokens, skipping whitespace and comments.
fn tokenize(content: &[u8]) -> Vec<Token> {
    let mut tokens = vec![];
    let len = content.len();
    let mut i = 0;
    let mut line_start = true;
    while i < len {
        let c = content[i];
        let start = i;
        if c == b'\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && content.get(i + 1) == Some(&b'/') {
            while i < len && content[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && content.get(i + 1) == Some(&b'*') {
            i += 2;
            while i < len && !(content[i] == b'*' && content.get(i + 1) == Some(&b'/')) {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        let at_line_start = line_start;
        line_start = false;
        let kind = if c == b'#' && at_line_start {
            // a preprocessor directive, including its continuation lines
            while i < len && content[i] != b'\n' {
                if content[i] == b'\\' && content.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                i += 1;
            }
            Kind::Other
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < len && (content[i].is_ascii_alphanumeric() || content[i] == b'_') {
                i += 1;
            }
            if content[i - 1] == b'R' && content.get(i) == Some(&b'"') {
                i = skip_raw_string(content, i);
                Kind::Other
            } else if matches!(content.get(i), Some(b'"' | b'\''))
                && matches!(&content[start..i], b"L" | b"u" | b"U" | b"u8")
            {
                i = skip_quoted(content, i);
                Kind::Other
            } else {
                Kind::Word
            }
        } else if c.is_ascii_digit()
            || (c == b'.' && content.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            // numbers, including digit separators (`1'000`) and exponents (`1e+3`)
            i += 1;
            while i < len {
                let n = content[i];
                let is_sign =
                    matches!(n, b'+' | b'-') && matches!(content[i - 1], b'e' | b'E' | b'p' | b'P');
                if !(n.is_ascii_alphanumeric() || matches!(n, b'.' | b'_' | b'\'') || is_sign) {
                    break;
                }
                i += 1;
            }
            Kind::Other
        } else if c == b'"' || c == b'\'' {
            i = skip_quoted(content, i);
            Kind::Other
        } else {
            i += 1;
            match c {
                b',' => Kind::Comma,
                b':' if content.get(i) == Some(&b':') => {
                    i += 1;
                    Kind::Other
                }
                b':' => Kind::Colon,
                b'(' => Kind::LParen,
                b')' => Kind::RParen,
                b'{' => Kind::LBrace,
                b'}' => Kind::RBrace,
                b';' => Kind::Semi,
                b'=' if content.get(i) == Some(&b'=') => {
                    i += 1;
                    Kind::Other
                }
                b'=' => Kind::Equal,
                b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^'
                    if content.get(i) == Some(&b'=') =>
                {
                    i += 1;
                    Kind::Other
                }
                _ => Kind::Other,
            }
        };
        tokens.push(Token {
            kind,
            span: start..i,
        });
    }
    tokens
}

/// Skip a string or character literal that starts (with its quote) at `start`.
///
/// Returns the offset after the closing quote.
fn skip_quoted(content: &[u8], start: usize) -> usize {
    let quote = content[start];
    let mut i = start + 1;
    while i < content.len() {
        match content[i] {
            b'\\' => i += 2,
            b'\n' => return i,
            c if c == quote => return i + 1,
            _ => i += 1,
        }
    }
    content.len()
}

/// Skip a raw string literal whose `"` is at `start` (eg. `R"x(...)x"`).
///
/// Returns the offset after the closing `"`.
fn skip_raw_string(content: &[u8], start: usize) -> usize {
    let Some(open) = content[start..].iter().position(|c| *c == b'(') else {
        return content.len();
    };
    let delimiter = &content[start + 1..start + open];
    let mut closing = vec![b')'];
    closing.extend_from_slice(delimiter);
    closing.push(b'"');
    content[start + open..]
        .windows(closing.len())
        .position(|w| w == closing.as_slice())
        .map_or(content.len(), |p| start + open + p + closing.len())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test {
    use super::cleanup;

    /// Delete each `[...]` from `marked`, then clean up around the deletions.
    fn clean(marked: &str) -> String {
        let mut patched = vec![];
        let mut edits = vec![];
        let mut skip = false;
        for c in marked.bytes() {
            match c {
                b'[' => {
                    skip = true;
                    edits.push(patched.len()..patched.len());
                }
                b']' => skip = false,
                _ if !skip => patched.push(c),
                _ => {}
            }
        }
        String::from_utf8(cleanup(patched, &edits)).unwrap()
    }

    #[test]
    fn ctor_initializers() {
        assert_eq!(clean("T() : [a(0)], [b(1)], [c(2)] {}"), "T()   {}");
        assert_eq!(clean("T() : [a(0)], b(1) {}"), "T() :  b(1) {}");
        assert_eq!(clean("T() : a(0), [b(1)] {}"), "T() : a(0)  {}");
        assert_eq!(clean("T() : a{0}, [b{1}], c{2} {}"), "T() : a{0},  c{2} {}");
        assert_eq!(clean("T() noexcept : [a(0)] {}"), "T() noexcept   {}");
        assert_eq!(
            clean("T() noexcept(true) : [s()] {}"),
            "T() noexcept(true)   {}"
        );
        assert_eq!(
            clean("T() noexcept(sizeof(int) > 2) : a(0), [s()] {}"),
            "T() noexcept(sizeof(int) > 2) : a(0)  {}"
        );
        assert_eq!(
            clean("T() try : [s()] {} catch (...) {}"),
            "T() try   {} catch (...) {}"
        );
        assert_eq!(
            clean("T(int x = int{0}) : [s()] {}"),
            "T(int x = int{0})   {}"
        );
        assert_eq!(
            clean("T() noexcept(noexcept(int{})) : [s()] {}"),
            "T() noexcept(noexcept(int{}))   {}"
        );
        // a `try` block is not a constructor
        assert_eq!(clean("try { f(); } [x];"), "try { f(); } ;");
        // specifiers before the name, and after the parameters
        assert_eq!(clean("T() throw() : [a(0)] {}"), "T() throw()   {}");
        assert_eq!(
            clean("explicit(true) T(int) : [a(0)] {}"),
            "explicit(true) T(int)   {}"
        );
        assert_eq!(
            clean("__attribute__((cold)) T() : [a(0)] {}"),
            "__attribute__((cold)) T()   {}"
        );
        assert_eq!(
            clean("T(Mutex* mu) LOCK_FUNCTION(mu) : [a(0)] {}"),
            "T(Mutex* mu) LOCK_FUNCTION(mu)   {}"
        );
        assert_eq!(
            clean("T() requires (N > 0) : [a(0)] {}"),
            "T() requires (N > 0)   {}"
        );
        assert_eq!(
            clean("T() requires C<U> : a(0), [b(0)] {}"),
            "T() requires C<U> : a(0)  {}"
        );
        assert_eq!(
            clean("template <class U> requires C<U> T(U) : [a(0)] {}"),
            "template <class U> requires C<U> T(U)   {}"
        );
        assert_eq!(
            clean("T() requires (N > 0) && (N < 10) : [a(0)] {}"),
            "T() requires (N > 0) && (N < 10)   {}"
        );
        assert_eq!(
            clean("T() noexcept requires C<U> || (N > 0) : [a(0)] {}"),
            "T() noexcept requires C<U> || (N > 0)   {}"
        );
        assert_eq!(
            clean("template <class U> requires (N > 0) T(U) noexcept : [a(0)] {}"),
            "template <class U> requires (N > 0) T(U) noexcept   {}"
        );
        assert_eq!(
            clean("T(const T&) : [x(1)]= default;"),
            "T(const T&)  = default;"
        );
        assert_eq!(
            clean("T(int v)\n    : [a(v)],\n      b(v) {}\n"),
            "T(int v)\n    : \n      b(v) {}\n"
        );
    }

    /// Separators in literals are not tokens, and other tokens are not separators.
    #[test]
    fn literals_and_operators() {
        let cases = [
            ("f(R\"x(a, )x\", [b]);", "f(R\"x(a, )x\" );"),
            (
                "f(u8\",\", L',', U\",\", [b]);",
                "f(u8\",\", L',', U\",\" );",
            ),
            ("f('\\'', ',', [b]);", "f('\\'', ',' );"),
            (
                "f(1e+3, 1'000, .5, 0x1p-2, [b]);",
                "f(1e+3, 1'000, .5, 0x1p-2 );",
            ),
            (
                "x == y, x += 1, x != 2, (x, [b]);",
                "x == y, x += 1, x != 2, (x );",
            ),
            (
                "#define M(a, b) \\\n  f(a, )\nf(x, [b]);",
                "#define M(a, b) \\\n  f(a, )\nf(x );",
            ),
            ("a = x ? f(1) : [g(2)], {}", "a = x ? f(1) : , {}"),
            (": [x], {}", ": , {}"),
            ("S() : [a()] {}", "S()   {}"),
            ("S<T>::S() : [a()] {}", "S<T>::S()   {}"),
            ("#if 1\nS() : [a()] {}", "#if 1\nS()   {}"),
            ("\"open, [b]", "\"open, "),
            ("/* open, [b]", "/* open, "),
            ("\"open\nf(x, [b]);", "\"open\nf(x );"),
            ("R\"x, [b]", "R\"x, "),
            // these `:` are not a constructor's initializer list
            ("x) : [a], {}", "x) : , {}"),
            ("; x) : [a], {}", "; x) : , {}"),
            ("noexcept : [a], {}", "noexcept : , {}"),
            ("x : [a], {}", "x : , {}"),
            ("x, f(1) : [a], {}", "x, f(1) : , {}"),
            ("c ? (int) f(1) : [a], {}", "c ? (int) f(1) : , {}"),
            ("if (c) f(1) : [a], {}", "if (c) f(1) : , {}"),
            ("c ? new (p) T(1) : [a], {}", "c ? new (p) T(1) : , {}"),
            ("x = c ? p->f() : [a], {}", "x = c ? p->f() : , {}"),
            (
                "x = c ? std::string() : [a], {}",
                "x = c ? std::string() : , {}",
            ),
            ("f(c ? p->g() : 0, [a]{1});", "f(c ? p->g() : 0, {1});"),
            ("x requires : [a], {}", "x requires : , {}"),
            ("case F(1):[ x = 1;] {}", "case F(1): {}"),
            ("{ case ns::F(1):[ x = 1;] {} }", "{ case ns::F(1): {} }"),
            ("case 0: case F(1):[ x = 1;] {}", "case 0: case F(1): {}"),
            (
                "case A ? F(0) : F(1):[ x = 1;] {}",
                "case A ? F(0) : F(1): {}",
            ),
            (
                "case 0: x = c ? 1 : 2; T() : [a()] {}",
                "case 0: x = c ? 1 : 2; T()   {}",
            ),
            // these `,` are not in a constructor's initializer list
            ("x; a, [b] {}", "x; a,  {}"),
            ("a, [b] {}", "a,  {}"),
            ("R\"x(open, [b]", "R\"x(open, "),
        ];
        for (marked, expected) in cases {
            assert_eq!(clean(marked), expected, "{marked}");
        }
    }

    /// A large initializer is not scanned again for every comma.
    #[test]
    fn large_initializer() {
        let values = vec!["0"; 200_000].join(", ");
        let source = format!("int a = {{{values}, [1]}};\nT() : [b(1)], c{{2}} {{}}\n");
        let expected = format!("int a = {{{values}, }};\nT() :  c{{2}} {{}}\n");
        assert_eq!(clean(&source), expected);
    }

    #[test]
    fn argument_lists() {
        assert_eq!(
            clean("static_assert(x > 1, [\"msg\"]);"),
            "static_assert(x > 1 );"
        );
        assert_eq!(clean("f([a], b);"), "f( b);");
        assert_eq!(clean("f(a, [b], c);"), "f(a,  c);");
    }

    #[test]
    fn left_alone() {
        // nothing was deleted next to these separators
        assert_eq!(clean("f(a, {1}); [x];"), "f(a, {1}); ;");
        // a braced argument is not a constructor's initializer
        assert_eq!(clean("f(a, [b]{1});"), "f(a, {1});");
        // `case (1): {` is not a constructor's initializer list
        assert_eq!(
            clean("switch (x) { case (1):[ y = 1;] {} }"),
            "switch (x) { case (1): {} }"
        );
        // separators in comments, strings and macros
        assert_eq!(clean("f(a /* , */, [b]);"), "f(a /* , */ );");
        assert_eq!(clean("s = \",\"[ x];"), "s = \",\";");
        assert_eq!(
            clean("#define M(a, b) f(a, , b)\nint [x];"),
            "#define M(a, b) f(a, , b)\nint ;"
        );
        // `::` is not a `:`
        assert_eq!(
            clean("T() : ::ns::Base(), [b(1)] {}"),
            "T() : ::ns::Base()  {}"
        );
    }
}
