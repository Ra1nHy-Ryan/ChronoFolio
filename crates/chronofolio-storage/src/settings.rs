use super::*;

/// Preferences are portable and never stored in the Windows registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickTarget {
    Independent,
    AppendDaily,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub hotkey_enabled: bool,
    pub hotkey: String,
    pub quick_target: QuickTarget,
    /// Zero disables idle saves. Explicit saves, navigation and close still commit.
    pub autosave_ms: u64,
    pub daily_backup: bool,
    pub quick_recovery: bool,
    disk: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey_enabled: false,
            hotkey: "Ctrl+Alt+J".into(),
            quick_target: QuickTarget::Independent,
            autosave_ms: 800,
            daily_backup: false,
            quick_recovery: false,
            disk: None,
        }
    }
}

fn parse(path: &Path, disk: Option<String>) -> io::Result<Settings> {
    let doc = day_document(path, disk.as_deref())?;
    let mut settings = Settings::default();
    for (key, target) in [
        ("hotkey_enabled", &mut settings.hotkey_enabled),
        ("daily_backup", &mut settings.daily_backup),
        ("quick_recovery", &mut settings.quick_recovery),
    ] {
        if let Some(field) = doc.get(key) {
            *target = field.as_bool().ok_or_else(|| invalid_data(path, key))?;
        }
    }
    if let Some(item) = doc.get("hotkey") {
        settings.hotkey = item
            .as_str()
            .ok_or_else(|| invalid_data(path, "hotkey"))?
            .to_owned();
    }
    if let Some(item) = doc.get("quick_target") {
        settings.quick_target = match item.as_str() {
            Some("independent") => QuickTarget::Independent,
            Some("append_daily") => QuickTarget::AppendDaily,
            _ => return Err(invalid_data(path, "quick_target")),
        };
    }
    if let Some(item) = doc.get("autosave_ms") {
        settings.autosave_ms =
            item.as_integer()
                .filter(|&ms| ms == 0 || (250..=60000).contains(&ms))
                .ok_or_else(|| invalid_data(path, "autosave_ms"))? as u64;
    }
    settings.disk = disk;
    Ok(settings)
}

impl DataDir {
    fn settings_path(&self) -> PathBuf {
        self.path.join(".chronofolio").join("settings.toml")
    }

    pub fn settings(&self) -> io::Result<Settings> {
        let path = self.settings_path();
        self.check_path(&path)?;
        parse(&path, read_optional(&path)?)
    }

    pub fn save_settings(&self, settings: &mut Settings) -> io::Result<()> {
        let _write = self.write_guard()?;
        let path = self.settings_path();
        self.check_path(&path)?;
        let mut doc = day_document(&path, settings.disk.as_deref())?;
        let mode = match settings.quick_target {
            QuickTarget::Independent => "independent",
            QuickTarget::AppendDaily => "append_daily",
        };
        for (key, mut new) in [
            ("hotkey", toml_edit::Value::from(settings.hotkey.as_str())),
            ("hotkey_enabled", settings.hotkey_enabled.into()),
            ("quick_target", mode.into()),
            ("autosave_ms", (settings.autosave_ms as i64).into()),
            ("daily_backup", settings.daily_backup.into()),
            ("quick_recovery", settings.quick_recovery.into()),
        ] {
            if let Some(old) = doc.get(key).and_then(Item::as_value) {
                *new.decor_mut() = old.decor().clone();
            }
            doc[key] = Item::Value(new);
        }
        let text = doc.to_string();
        let verified = parse(&path, Some(text.clone()))?;
        fs::create_dir_all(path.parent().unwrap())?;
        save_checked(&path, settings.disk.as_deref(), &text)?;
        *settings = verified;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preferences_are_opt_in_portable_and_preserve_unknown_settings() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        assert_eq!(data.settings()?, Settings::default());
        let path = data.settings_path();
        assert!(!path.exists());
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, "future = 42 # keep\nautosave_ms = 500 # delay\n")?;
        let mut settings = data.settings()?;
        let mut stale = settings.clone();
        settings.hotkey_enabled = true;
        settings.quick_recovery = true;
        settings.daily_backup = true;
        settings.quick_target = QuickTarget::AppendDaily;
        settings.autosave_ms = 0;
        data.save_settings(&mut settings)?;
        assert_eq!(data.settings()?, settings);
        assert!(data.save_settings(&mut stale).is_err());
        let saved = fs::read_to_string(&path)?;
        assert!(saved.contains("future = 42 # keep"));
        assert!(saved.contains("autosave_ms = 0 # delay"));
        settings.autosave_ms = 1;
        assert!(data.save_settings(&mut settings).is_err());
        assert_eq!(fs::read_to_string(path)?, saved);
        Ok(())
    }
}
