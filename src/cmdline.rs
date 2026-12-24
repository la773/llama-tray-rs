//! Command-line resolution.
//!
//! Order matters (parity with Python `ProcessServer.start`): expand env
//! vars on the whole string, split into argv, then expand `~` **per
//! token** — so `~` can appear mid-line (e.g. `--model ~/x.gguf`), which
//! a whole-string expanduser would miss.

use crate::error::CmdlineError;

/// Resolve a raw server command line into an argv list.
///
/// # Errors
///
/// [`CmdlineError::Empty`] if the command is blank, [`CmdlineError::Parse`]
/// if it cannot be expanded or split (unbalanced quotes, malformed `$VAR`).
pub fn resolve_command(raw: &str) -> Result<Vec<String>, CmdlineError> {
    if raw.trim().is_empty() {
        return Err(CmdlineError::Empty);
    }
    let expanded = shellexpand::env(raw).map_err(|e| CmdlineError::Parse {
        reason: e.to_string(),
    })?;
    let mut argv = split_command(&expanded)?;
    if argv.is_empty() {
        return Err(CmdlineError::Empty);
    }
    // Per-token tilde expansion (parity: os.path.expanduser per token).
    argv = argv
        .into_iter()
        .map(|t| shellexpand::tilde(&t).into_owned())
        .collect();
    Ok(argv)
}

/// Split a command line into argv (platform-specific).
#[cfg(not(windows))]
fn split_command(line: &str) -> Result<Vec<String>, CmdlineError> {
    shell_words::split(line).map_err(|e| CmdlineError::Parse {
        reason: e.to_string(),
    })
}

/// Windows: quote-aware whitespace split so backslashes survive.
/// Mirrors the Python regex tokenizer `"[^"]*"|'[^']*'|\S+`: a quoted run
/// (single or double) becomes one token with its quotes stripped; an
/// unbalanced quote keeps its opening quote (parity with the `\S+` arm).
/// Infallible by design; the `Result` wrapper is kept so both platforms
/// share one call site (`resolve_command` uses `?`).
#[cfg(windows)]
#[allow(clippy::unnecessary_wraps)]
fn split_command(line: &str) -> Result<Vec<String>, CmdlineError> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        if c == '"' || c == '\'' {
            let quote = c;
            chars.next();
            let mut token = String::new();
            let mut closed = false;
            for ch in chars.by_ref() {
                if ch == quote {
                    closed = true;
                    break;
                }
                token.push(ch);
            }
            tokens.push(if closed {
                token
            } else {
                format!("{quote}{token}")
            });
        } else {
            let mut token = String::new();
            for ch in chars.by_ref() {
                if ch.is_whitespace() {
                    break;
                }
                token.push(ch);
            }
            tokens.push(token);
        }
    }
    Ok(tokens)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::missing_docs_in_private_items
)]
mod tests {
    use super::*;

    #[test]
    fn empty_command_is_error() {
        assert!(matches!(resolve_command(""), Err(CmdlineError::Empty)));
        assert!(matches!(resolve_command("   "), Err(CmdlineError::Empty)));
    }

    #[test]
    fn simple_split() {
        let argv = resolve_command("llama-server -m model.gguf").unwrap();
        assert_eq!(argv, vec!["llama-server", "-m", "model.gguf"]);
    }

    #[test]
    fn quoted_argument_stays_one_token() {
        let argv = resolve_command(r#"llama-server -m "my model.gguf""#).unwrap();
        assert_eq!(argv, vec!["llama-server", "-m", "my model.gguf"]);
    }

    #[test]
    fn unbalanced_quote_handling() {
        let result = resolve_command(r#"llama-server -m "unclosed"#);
        // Unix (shell_words): an unbalanced quote is a parse error.
        #[cfg(unix)]
        assert!(matches!(result, Err(CmdlineError::Parse { .. })));
        // Windows (hand-rolled tokenizer): parity with Python's `\S+` arm —
        // the token keeps its opening quote instead of erroring.
        #[cfg(windows)]
        {
            let argv = result.unwrap();
            assert_eq!(argv[2], "\"unclosed");
        }
    }

    #[test]
    fn per_token_tilde_expansion() {
        // `~` mid-line (after --model) must still expand. shellexpand
        // reads HOME (set in any test env); assert the token no longer starts
        // with `~` rather than pinning a fake home via the unsafe set_var.
        let argv = resolve_command("llama-server --model ~/x.gguf").unwrap();
        assert!(
            !argv[2].starts_with('~'),
            "mid-line ~ expanded per token, got {}",
            argv[2]
        );
    }

    #[test]
    fn env_var_expansion() {
        // Pick an env var that is set on every platform and contains no
        // whitespace, so the post-expansion split keeps it a single token
        // (HOME on unix; COMSPEC, e.g. C:\Windows\system32\cmd.exe, on
        // Windows).
        #[cfg(unix)]
        let var = "HOME";
        #[cfg(windows)]
        let var = "COMSPEC";
        let value = std::env::var(var).unwrap();
        assert!(!value.contains(char::is_whitespace));
        let argv = resolve_command(&format!("llama-server -m ${var}")).unwrap();
        assert_eq!(argv[2], value);
    }
}
