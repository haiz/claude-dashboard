//! State and rules of the Add Profile dialog (port of macOS `AddProfileForm`). The folder follows
//! the name until the user types or browses one of their own.
//!
//! ```text
//! let mut form = AddProfileForm::default();
//! form.name_changed("Pipeline", &store.env().home);   // path: C:\Users\me\.claude-pipeline
//! let profile = form.save(&store)?;                   // then coordinator.accounts_changed()
//! ```

use super::store::{ProfileStore, ProfileStoreError};
use super::Profile;
use crate::config_dir::{canonical, slug, suggested_path};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddProfileError {
    Store(ProfileStoreError),
    CannotCreateFolder,
}

impl AddProfileError {
    /// Inline text under the fields.
    pub fn message(self) -> &'static str {
        match self {
            AddProfileError::Store(e) => e.message(),
            AddProfileError::CannotCreateFolder => "The folder could not be created.",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddProfileForm {
    pub name: String,
    pub path: String,
    path_edited: bool,
}

impl AddProfileForm {
    pub fn name_changed(&mut self, name: &str, home: &str) {
        self.name = name.to_string();
        if !self.path_edited {
            self.path = if slug(name).is_empty() { String::new() } else { suggested_path(name, home) };
        }
    }

    /// An emptied field goes back to following the name.
    pub fn path_changed(&mut self, path: &str) {
        self.path = path.to_string();
        self.path_edited = !path.is_empty();
    }

    /// Validates, creates the folder when it is missing, then adds the profile. Nothing is created
    /// when validation fails; an existing folder is left alone.
    pub fn save(&self, store: &ProfileStore) -> Result<Profile, AddProfileError> {
        if let Some(e) = store.validate(&self.name, &self.path) {
            return Err(AddProfileError::Store(e));
        }
        let folder = canonical(&self.path, &store.env().home)
            .ok_or(AddProfileError::Store(ProfileStoreError::InvalidPath))?;
        std::fs::create_dir_all(folder).map_err(|_| AddProfileError::CannotCreateFolder)?;
        store.add(&self.name, &self.path).map_err(AddProfileError::Store)
    }
}

#[cfg(test)]
mod tests {
    use super::super::store::tests::Dir;
    use super::*;

    #[test]
    fn the_path_follows_the_name_until_edited() {
        let d = Dir::new();
        let home = d.path("");
        let mut f = AddProfileForm::default();
        f.name_changed("Pipeline", &home);
        assert_eq!(f.path, d.path(".claude-pipeline"));
        f.name_changed("!!", &home);
        assert_eq!(f.path, "", "no slug, no path");
        f.path_changed("X");
        f.name_changed("Work", &home);
        assert_eq!(f.path, "X");
        f.path_changed("");
        f.name_changed("Work 2", &home);
        assert_eq!(f.path, d.path(".claude-work-2"));
    }

    #[test]
    fn save_creates_a_missing_folder_and_keeps_an_existing_one() {
        let d = Dir::new();
        let store = d.open();
        let mut f = AddProfileForm::default();
        f.name_changed("New", &d.path(""));
        f.path_changed("~/deep/.claude-new");
        let p = f.save(&store).unwrap();
        assert!(std::path::Path::new(p.config_dir.as_ref().unwrap()).is_dir());
        std::fs::create_dir(d.path("old")).unwrap();
        std::fs::write(d.0.path().join("old").join("settings.json"), "mine").unwrap();
        f.path_changed(&d.path("old"));
        f.save(&store).unwrap();
        assert_eq!(std::fs::read_to_string(d.0.path().join("old").join("settings.json")).unwrap(), "mine");
    }

    #[test]
    fn a_rejected_save_leaves_no_folder() {
        let d = Dir::new();
        let store = d.open();
        let mut f = AddProfileForm::default();
        f.path_changed(&d.path("x"));
        assert_eq!(f.save(&store), Err(AddProfileError::Store(ProfileStoreError::EmptyName)));
        assert!(!d.0.path().join("x").exists());
        // A file where the folder should go.
        std::fs::write(d.0.path().join("x"), "").unwrap();
        f.name_changed("n", &d.path(""));
        let e = f.save(&store).unwrap_err();
        assert_eq!((e, e.message()), (AddProfileError::CannotCreateFolder, "The folder could not be created."));
        assert_eq!(store.profiles().len(), 1);
    }
}
