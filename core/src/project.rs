use std::path::{Path, PathBuf};

/// What the user typed as a folder. `~` is their home.
pub fn typed_folder(home: &Path, typed: &str) -> PathBuf {
    let typed = typed.trim();
    match typed.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => home.join(rest.trim_start_matches(['/', '\\'])),
        _ => typed.into(),
    }
}

/// The nearest folder above `cwd` that is a git repository (or worktree), otherwise `cwd` itself.
/// The home folder never counts as the project of something inside it.
pub fn find_project_root(cwd: &str, home: &Path) -> String {
    let start = Path::new(cwd);
    let root = start
        .ancestors()
        .take_while(|dir| *dir != home && dir.parent().is_some())
        .find(|dir| dir.join(".git").exists())
        .and_then(Path::to_str)
        .unwrap_or(cwd);
    // Windows programs disagree on "c:" and "C:"; it is the same project.
    match root.as_bytes() {
        [drive, b':', b'\\' | b'/', ..] => format!("{}{}", drive.to_ascii_uppercase() as char, &root[1..]),
        _ => root.to_string(),
    }
}

pub fn project_name(root: &str, home: &Path) -> String {
    if root.is_empty() {
        return "?".into();
    }
    if Path::new(root) == home {
        return "~".into();
    }
    Path::new(root).file_name().map_or_else(|| root.to_string(), |name| name.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn project_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        for dir in ["shop/.git", "shop/src/api", "shop-wt/src", "notes/a", ".git"] {
            fs::create_dir_all(home.join(dir)).unwrap();
        }
        fs::write(home.join("shop-wt/.git"), "gitdir: x").unwrap();
        let at = |dir: &str| home.join(dir).to_str().unwrap().to_string();
        let root = |dir: &str| find_project_root(&at(dir), &home);
        assert_eq!(root("shop/src/api"), at("shop"));
        assert_eq!(root("shop-wt/src"), at("shop-wt"), "a worktree is its own project");
        assert_eq!(root("notes/a"), at("notes/a"), "no repository: the folder itself");
        assert_eq!(root("gone/x"), at("gone/x"), "a missing folder is fine");
        assert_eq!(find_project_root(home.to_str().unwrap(), &home), home.to_str().unwrap());
        assert_eq!(find_project_root("", &home), "");
        assert_eq!(find_project_root("c:\\shop", &home), "C:\\shop", "Windows drive letters come in both cases");
    }

    #[test]
    fn names() {
        let home = Path::new("/h");
        assert_eq!(project_name("/h/shop", home), "shop");
        assert_eq!(project_name("/h", home), "~");
        assert_eq!(project_name("", home), "?");
        assert_eq!(project_name("/", home), "/");
    }
}
