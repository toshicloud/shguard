//! Path operands as scope paths. A path is resolved against the command's folder by its text
//! alone: the analyzer reaches no filesystem, so it refuses any path whose text does not say where
//! it points.

use super::verdict::Refusal;

/// The scope path `operand` names when the command runs in `cwd`: absolute when either is, else
/// relative to the workspace root, which an empty `cwd` stands for, with `.` for the root itself.
/// `.` steps and repeated or trailing slashes are dropped.
///
/// Refused: an empty operand; one that starts with `~`, which a shell expands to a home folder;
/// one holding `*`, `?` or `[`, which a path spec reads as a glob; one holding a NUL byte; and one
/// with a `..` step anywhere in it or in `cwd`, since the OS resolves `..` through symlinks the
/// text does not show, and a relative `..` can leave the root.
pub fn resolve(cwd: &str, operand: &str) -> Result<String, Refusal> {
    if operand.is_empty() {
        return Err(Refusal::new("an empty path operand"));
    }
    if operand.starts_with('~') {
        return Err(Refusal::new(format!(
            "path `{operand}` starts with `~`, which a shell expands to a home folder"
        )));
    }
    if operand.contains(['*', '?', '[']) {
        return Err(Refusal::new(format!("path `{operand}` reads as a glob")));
    }
    if operand.contains('\0') {
        return Err(Refusal::new("a path operand holds a NUL"));
    }
    let (absolute, mut parts) = if operand.starts_with('/') {
        (true, Vec::new())
    } else {
        folder(cwd)?
    };
    for part in operand.split('/') {
        step(&mut parts, part, operand)?;
    }
    Ok(written(absolute, &parts))
}

/// The folder a command runs in, as resolved parts: whether it is absolute, and its components.
pub fn folder(cwd: &str) -> Result<(bool, Vec<String>), Refusal> {
    if cwd.starts_with('~') || cwd.contains(['*', '?', '[', '\0']) {
        return Err(Refusal::new(format!("folder `{cwd}` isn't a plain path")));
    }
    let mut parts = Vec::new();
    for part in cwd.split('/') {
        step(&mut parts, part, cwd)?;
    }
    Ok((cwd.starts_with('/'), parts))
}

/// The scope path of a resolved folder or file.
pub fn written(absolute: bool, parts: &[String]) -> String {
    match (absolute, parts.is_empty()) {
        (true, _) => format!("/{}", parts.join("/")),
        (false, true) => ".".to_string(),
        (false, false) => parts.join("/"),
    }
}

/// The folder `cwd` itself as a scope path.
pub fn here(cwd: &str) -> Result<String, Refusal> {
    let (absolute, parts) = folder(cwd)?;
    Ok(written(absolute, &parts))
}

/// Everything under `path`: the path spec for a folder and all it holds.
pub fn under(path: &str) -> String {
    match path {
        "." => "**".to_string(),
        "/" => "/**".to_string(),
        _ => format!("{path}/**"),
    }
}

fn step(parts: &mut Vec<String>, part: &str, whole: &str) -> Result<(), Refusal> {
    match part {
        "" | "." => Ok(()),
        ".." => Err(Refusal::new(format!(
            "path `{whole}` has a `..` step, which the system takes through links the analyzer can't see"
        ))),
        _ => {
            parts.push(part.to_string());
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_operand_joins_the_folder_and_an_absolute_one_stands_alone() {
        assert_eq!(resolve("/w", "a/b").unwrap(), "/w/a/b");
        assert_eq!(resolve("/w/", "./a//b/").unwrap(), "/w/a/b");
        assert_eq!(resolve("/w", "/etc/hosts").unwrap(), "/etc/hosts");
        assert_eq!(resolve("", "src/lib.rs").unwrap(), "src/lib.rs");
        assert_eq!(resolve("", ".").unwrap(), ".");
        assert_eq!(resolve("sub", ".").unwrap(), "sub");
        assert_eq!(resolve("/", ".").unwrap(), "/");
        assert_eq!(under("."), "**");
        assert_eq!(under("/w"), "/w/**");
    }

    #[test]
    fn a_path_whose_text_doesnt_say_where_it_points_is_refused() {
        for operand in [
            "", "~/x", "~", "*.md", "a?", "[ab]", "../x", "a/../b", "/w/..",
        ] {
            assert!(resolve("/w", operand).is_err(), "{operand:?}");
        }
        assert!(resolve("/w/../x", "a").is_err());
        assert!(resolve("~/w", "a").is_err());
    }

    #[test]
    fn a_harmless_twin_of_each_refusal_resolves() {
        for operand in ["x~", "a.b", "..x", "x..", "a/.b"] {
            assert!(resolve("/w", operand).is_ok(), "{operand:?}");
        }
    }
}
