use std::{
    fs, io,
    path::{Path, PathBuf},
};

fn marker() -> io::Result<PathBuf> {
    let dir = std::env::var_os("BUGARIUM_SETTINGS_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|p| p.join("Library/Application Support/Bugarium")))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home directory"))?;
    Ok(dir.join("hide-critters"))
}

pub fn hidden() -> bool {
    marker().and_then(|p| p.try_exists()).unwrap_or_else(|err| {
        eprintln!("Could not read critter preference: {err}");
        false
    })
}

pub fn save(hidden: bool) {
    if let Err(err) = marker().and_then(|p| set_marker(&p, hidden)) {
        eprintln!("Could not save critter preference: {err}");
    }
}

fn set_marker(path: &Path, hidden: bool) -> io::Result<()> {
    if hidden {
        fs::create_dir_all(path.parent().unwrap())?;
        match fs::File::create_new(path) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && path.is_file() => Ok(()),
            Err(e) => Err(e),
        }
    } else {
        match fs::remove_file(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

#[test]
fn preference_survives_repeated_toggles() {
    let dir = std::env::temp_dir().join(format!("bugarium-settings-{}", std::process::id()));
    let path = dir.join("hide-critters");
    for hidden in [false, true, true, false, false] {
        set_marker(&path, hidden).unwrap();
        assert_eq!(path.try_exists().unwrap(), hidden);
    }
    fs::remove_dir(dir).unwrap();
}
