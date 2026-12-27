//! Profiles: separate people sharing one install (a TV, a family computer).
//!
//! Each profile has its own saved titles, watch history, Continue Watching and settings. The **default**
//! profile is the original one: its data lives in the main database, so everything that already worked
//! (sync, add-ons, existing data) is unchanged and nothing had to be migrated. Every extra profile gets a
//! small database file of its own under `profiles/`, with the same layout and its own sync queue.
//! Add-ons, network approvals and the sync account are shared by the whole device.
//!
//! With a sync server that keeps profiles apart (`FEATURE_PROFILES`), every profile syncs: the list itself (name and
//! color, never the PIN) and each profile's library and settings, tagged with its id. Against an older server only
//! the default profile syncs, as before, and the others' changes wait in their queues.
//!
//! A PIN is a convenience lock that keeps someone from opening a profile by accident (a child on the grown-ups'
//! profile), not protection against anyone who can read the files on the device.

use crate::{AppCore, AppError, AppEvent, AppResult, ErrorCode, Settings};
use nimbus_local_store::Store;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub const DEFAULT_ID: &str = "default";
const KEY: &str = "profiles";
const DIR: &str = "profiles";
pub const MAX_PROFILES: usize = 8;
const PALETTE: &[&str] = &["#F59E0B", "#FB7185", "#34D399", "#60A5FA", "#FDBA74", "#2DD4BF", "#F472B6", "#A3E635"];
const PIN_ROUNDS: u32 = 20_000;
const MAX_PIN_TRIES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    id: String,
    name: String,
    color: String,
    #[serde(default)]
    pin_salt: Option<String>,
    #[serde(default)]
    pin_hash: Option<String>,
    created_at: String,
    /// When the name or color last changed (or the profile was created), for merging with other devices: the newest
    /// change wins. Unset on profiles from before sync covered them; `created_at` stands in.
    #[serde(default)]
    updated_at: Option<String>,
}

impl Record {
    fn changed_at(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        chrono::DateTime::parse_from_rfc3339(self.updated_at.as_deref().unwrap_or(&self.created_at)).ok().map(|t| t.to_utc())
    }
}

impl Blob {
    /// With the main profile in it, which always exists.
    fn with_main(mut self) -> Self {
        if !self.profiles.iter().any(|p| p.id == DEFAULT_ID) {
            let main = Record {
                id: DEFAULT_ID.into(),
                name: "Main".into(),
                color: PALETTE[0].into(),
                pin_salt: None,
                pin_hash: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
            };
            self.profiles.insert(0, main);
        }
        self
    }

    fn find(&mut self, id: &str) -> AppResult<&mut Record> {
        self.profiles.iter_mut().find(|p| p.id == id).ok_or_else(|| AppError::not_found("That profile doesn't exist"))
    }

    /// The profile whose PIN was checked against `checked`, unless its PIN has been changed since.
    fn find_with_pin_of(&mut self, checked: &Record) -> AppResult<&mut Record> {
        let rec = self.find(&checked.id)?;
        if rec.pin_hash != checked.pin_hash {
            return Err(AppError::invalid("This profile's PIN was just changed. Try again."));
        }
        Ok(rec)
    }

    /// Whether another profile can be added, called `name`.
    fn room_for(&self, name: &str) -> AppResult<()> {
        if self.profiles.len() >= MAX_PROFILES {
            return Err(AppError::invalid(format!("Up to {MAX_PROFILES} profiles")));
        }
        if self.profiles.iter().any(|p| p.name.eq_ignore_ascii_case(name)) {
            return Err(AppError::invalid("There's already a profile with that name"));
        }
        Ok(())
    }

    fn next_color(&self) -> String {
        PALETTE[self.profiles.len() % PALETTE.len()].to_owned()
    }

    fn remove(&mut self, id: &str) {
        self.profiles.retain(|p| p.id != id);
        if self.last_used == id {
            self.last_used = DEFAULT_ID.into();
        }
    }

    /// See [`AppCore::apply_remote_profiles`]. Returns whether anything changed, and the ids of removed profiles.
    fn merge(&mut self, remote: Vec<RemoteProfile>) -> (bool, Vec<String>) {
        let mut changed = false;
        let mut removed = Vec::new();
        for r in remote {
            // Ids name files under profiles/: only ids this app could have made are accepted.
            if !safe_id(&r.id) || r.id == DEFAULT_ID {
                continue;
            }
            let local = self.profiles.iter_mut().find(|p| p.id == r.id);
            if let Some(l) = &local
                && l.changed_at().is_some_and(|t| t >= r.at)
            {
                continue;
            }
            match (local, r.deleted) {
                (Some(_), true) => {
                    self.remove(&r.id);
                    removed.push(r.id);
                }
                (None, true) => continue,
                (Some(l), false) => {
                    if let Ok(name) = clean_name(&r.name) {
                        l.name = name;
                    }
                    if let Some(c) = clean_color(&r.color) {
                        l.color = c;
                    }
                    l.updated_at = Some(r.at.to_rfc3339());
                }
                (None, false) => {
                    if self.profiles.len() >= MAX_PROFILES {
                        tracing::warn!("a synced profile was not added: this device already has {MAX_PROFILES}");
                        continue;
                    }
                    let Ok(name) = clean_name(&r.name) else { continue };
                    let color = clean_color(&r.color).unwrap_or_else(|| self.next_color());
                    let at = r.at.to_rfc3339();
                    self.profiles.push(Record {
                        id: r.id,
                        name,
                        color,
                        pin_salt: None,
                        pin_hash: None,
                        created_at: at.clone(),
                        updated_at: Some(at),
                    });
                }
            }
            changed = true;
        }
        (changed, removed)
    }
}

/// The profile list, as stored in the main database.
fn read_blob(s: &Store) -> nimbus_local_store::Result<Blob> {
    Ok(s.get_pref::<Blob>(KEY)?.unwrap_or_default().with_main())
}

/// What the user sees when the profile list can't be read. The stored list is left as it is, never replaced.
fn unreadable(e: nimbus_local_store::StoreError) -> AppError {
    tracing::error!("couldn't read the profile list: {e}");
    AppError::new(ErrorCode::Storage, "Couldn't read your list of profiles. Nothing was deleted. Restart Nimbus to try again.")
}

/// Queue a change to the profile list for sync (servers that keep profiles apart), and record its time.
fn queue_change(s: &mut Store, rec: &mut Record, deleted: bool) {
    let at = nimbus_local_store::change_time(rec.changed_at()).to_rfc3339();
    rec.updated_at = Some(at.clone());
    if let Err(e) = s.queue_profile_change(&rec.id, &rec.name, &rec.color, deleted, &at) {
        tracing::warn!("couldn't queue a profile change for sync: {e}");
    }
}

/// A profile as the sync server describes it.
pub(crate) struct RemoteProfile {
    pub id: String,
    pub name: String,
    pub color: String,
    pub deleted: bool,
    pub at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Blob {
    profiles: Vec<Record>,
    /// Show the "Who's watching?" screen each time the app starts (when there is more than one profile).
    ask_at_launch: bool,
    last_used: String,
}

impl Default for Blob {
    fn default() -> Self {
        Self { profiles: Vec::new(), ask_at_launch: true, last_used: DEFAULT_ID.into() }
    }
}

/// Where the active profile's library lives: `None` is the main database (the default profile).
pub(crate) struct ActiveProfile {
    pub id: String,
    pub store: Option<Arc<Mutex<Store>>>,
}

impl Default for ActiveProfile {
    fn default() -> Self {
        Self { id: DEFAULT_ID.into(), store: None }
    }
}

/// Wrong-PIN counting, so a PIN can't be guessed by hammering the button. Counted per profile: guessing at one
/// profile doesn't lock the others.
#[derive(Default)]
pub(crate) struct PinGuard {
    by_profile: std::collections::HashMap<String, PinAttempts>,
}

#[derive(Default)]
struct PinAttempts {
    failures: u32,
    last_failure: Option<Instant>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileView {
    pub id: String,
    pub name: String,
    pub color: String,
    pub has_pin: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilesView {
    pub profiles: Vec<ProfileView>,
    pub active_id: String,
    /// The app should show "Who's watching?" before anything else.
    pub needs_choice: bool,
    pub ask_at_launch: bool,
}

fn hash_pin(salt: &str, pin: &str) -> String {
    let mut h = Sha256::digest(format!("{salt}:{pin}").as_bytes());
    for _ in 0..PIN_ROUNDS {
        h = Sha256::digest(h);
    }
    h.iter().map(|b| format!("{b:02x}")).collect()
}

/// [`hash_pin`] on the blocking pool: it is tens of thousands of hash rounds.
async fn hash_pin_blocking(salt: String, pin: String) -> AppResult<String> {
    tokio::task::spawn_blocking(move || hash_pin(&salt, &pin)).await.map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))
}

/// Open (creating the folder and running migrations for) a profile's database file.
fn open_store_at(path: &std::path::Path) -> AppResult<Arc<Mutex<Store>>> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| AppError::new(ErrorCode::Storage, format!("can't create the profiles folder: {e}")))?;
    }
    Ok(Arc::new(Mutex::new(Store::open_profile(path)?)))
}

/// Open connections to extra profiles' databases, by profile id.
pub(crate) type ProfileStores = Arc<Mutex<std::collections::HashMap<String, Arc<Mutex<Store>>>>>;

/// The open connection for `id`, or a new one.
fn cached_store(stores: &ProfileStores, id: &str, path: &std::path::Path) -> AppResult<Arc<Mutex<Store>>> {
    let mut stores = stores.lock();
    if let Some(store) = stores.get(id) {
        return Ok(store.clone());
    }
    let store = open_store_at(path)?;
    stores.insert(id.to_owned(), store.clone());
    Ok(store)
}

fn valid_pin(pin: &str) -> bool {
    (4..=8).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit())
}

fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    if getrandom::getrandom(&mut b).is_err() {
        // Only reachable if the OS has no randomness; a clock-derived value still keeps ids and salts distinct.
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        b.iter_mut().enumerate().for_each(|(i, x)| *x = (t >> (i % 16 * 8)) as u8);
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn clean_name(raw: &str) -> AppResult<String> {
    let n = raw.trim();
    if n.is_empty() || n.chars().count() > 24 || n.chars().any(char::is_control) {
        return Err(AppError::invalid("A profile name is 1 to 24 characters"));
    }
    Ok(n.to_owned())
}

fn clean_color(raw: &str) -> Option<String> {
    let c = raw.trim();
    (c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|d| d.is_ascii_hexdigit())).then(|| c.to_ascii_uppercase())
}

/// A profile id the sync protocol accepts (lowercase letters, digits, `-`, `_`; 1..=64), so every id the server can
/// hand us is also usable here, and none can point outside the profiles folder.
fn safe_id(id: &str) -> bool {
    nimbus_sync_protocol::valid_profile_id(id)
}

impl AppCore {
    pub(crate) fn profile_store(&self) -> Arc<Mutex<Store>> {
        self.profile.read().store.clone().unwrap_or_else(|| self.store.clone())
    }

    /// The profile in use and its database, taken together so they can't be of two different profiles.
    pub(crate) fn active_profile_store(&self) -> (String, Arc<Mutex<Store>>) {
        let p = self.profile.read();
        (p.id.clone(), p.store.clone().unwrap_or_else(|| self.store.clone()))
    }

    pub(crate) fn active_profile_id(&self) -> String {
        self.profile.read().id.clone()
    }

    async fn blob(&self) -> AppResult<Blob> {
        self.db(|s| Ok(read_blob(s))).await?.map_err(unreadable)
    }

    /// Change the profile list: read, change and save it without letting go of the database, so that two edits at the
    /// same time (a sync and a rename, say) can't undo each other. Nothing is saved if `f` fails. `f` runs off the async
    /// workers and gets the database too, to queue the change for sync.
    async fn update_blob<T: Send + 'static>(&self, f: impl FnOnce(&mut Blob, &mut Store) -> AppResult<T> + Send + 'static) -> AppResult<T> {
        self.db(move |s| {
            let mut blob = match read_blob(s) {
                Ok(blob) => blob,
                Err(e) => return Ok(Err(unreadable(e))),
            };
            let result = f(&mut blob, s);
            if result.is_ok() {
                s.set_pref(KEY, &blob, false)?;
            }
            Ok(result)
        })
        .await?
    }

    fn profile_path(&self, id: &str) -> AppResult<PathBuf> {
        if !safe_id(id) {
            return Err(AppError::invalid("That isn't a profile"));
        }
        Ok(self.data_dir.join(DIR).join(format!("{id}.db")))
    }

    fn open_profile_store(&self, id: &str) -> AppResult<Arc<Mutex<Store>>> {
        cached_store(&self.profile_stores, id, &self.profile_path(id)?)
    }

    /// [`Self::open_profile_store`] on the blocking pool, for use from async code (it touches the disk and migrates).
    async fn open_profile_store_blocking(&self, id: &str) -> AppResult<Arc<Mutex<Store>>> {
        let path = self.profile_path(id)?;
        let (stores, id) = (self.profile_stores.clone(), id.to_owned());
        tokio::task::spawn_blocking(move || cached_store(&stores, &id, &path))
            .await
            .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
    }

    /// `extra_profile_ids` without touching the database on the async worker.
    pub(crate) async fn extra_profile_ids_blocking(&self) -> Vec<String> {
        let blob = self.db(|s| s.get_pref::<Blob>(KEY)).await.ok().flatten().unwrap_or_default();
        blob.profiles.into_iter().filter(|p| p.id != DEFAULT_ID).map(|p| p.id).collect()
    }

    /// [`Self::store_for_profile`] without opening a database on the async worker.
    pub(crate) async fn store_for_profile_blocking(&self, id: &str) -> AppResult<Arc<Mutex<Store>>> {
        {
            let p = self.profile.read();
            if p.id == id
                && let Some(s) = &p.store
            {
                return Ok(s.clone());
            }
        }
        self.open_profile_store_blocking(id).await
    }

    /// The database of an extra profile: the open one if it is in use, otherwise a new connection to its file.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn store_for_profile(&self, id: &str) -> AppResult<Arc<Mutex<Store>>> {
        {
            let p = self.profile.read();
            if p.id == id
                && let Some(s) = &p.store
            {
                return Ok(s.clone());
            }
        }
        self.open_profile_store(id)
    }

    /// Every extra profile's name and color, queued as if just changed but with the time they really changed, so the
    /// server (last writer wins) keeps whichever device changed them last. Used when profile sync starts.
    pub(crate) async fn queue_all_profiles_for_sync(&self) -> AppResult<()> {
        self.db(|s| {
            for rec in read_blob(s)?.profiles.iter().filter(|p| p.id != DEFAULT_ID) {
                let at = rec.updated_at.as_ref().unwrap_or(&rec.created_at);
                s.queue_profile_change(&rec.id, &rec.name, &rec.color, false, at)?;
            }
            Ok(())
        })
        .await
    }

    /// Merge the profile list from the sync server: newer names and colors win, new profiles appear (without a PIN:
    /// PINs never leave a device), removed ones are deleted here too. A profile removed while it is in use here
    /// hands over to the default profile first. Returns whether anything changed.
    pub(crate) async fn apply_remote_profiles(&self, remote: Vec<RemoteProfile>) -> AppResult<bool> {
        let (changed, removed) = self.update_blob(move |blob, _| Ok(blob.merge(remote))).await?;
        if !changed {
            return Ok(false);
        }
        if removed.iter().any(|id| *id == self.profile.read().id) {
            // The profile in use was removed on another device: carry on in the main profile.
            let _ = self.stop().await;
            *self.profile.write() = ActiveProfile::default();
            self.forget_settings();
            // What belonged to the profile that went away must not carry into the main one (as when switching).
            self.forget_subtitle_language();
            self.forget_last_source_note();
            self.emit(AppEvent::LibraryChanged);
            self.emit(AppEvent::SettingsChanged);
        }
        for id in removed {
            self.remove_profile_files(&id).await;
        }
        self.emit(AppEvent::ProfileChanged);
        Ok(true)
    }

    async fn remove_profile_files(&self, id: &str) {
        let Ok(path) = self.profile_path(id) else { return };
        // Closed first: an open database can't be deleted.
        self.profile_stores.lock().remove(id);
        let _ = tokio::task::spawn_blocking(move || {
            for suffix in ["", "-wal", "-shm"] {
                let mut p = path.clone().into_os_string();
                p.push(suffix);
                let _ = std::fs::remove_file(PathBuf::from(p));
            }
        })
        .await;
    }

    /// At start-up: make sure the default profile exists, and decide whether to ask who is watching. A list that can't
    /// be read is left alone: saving over it would lose the other profiles. The app then opens in the main profile.
    pub(crate) fn init_profiles(&self) {
        let blob = {
            let mut store = self.store.lock();
            match read_blob(&store) {
                Ok(blob) => {
                    if let Err(e) = store.set_pref(KEY, &blob, false) {
                        tracing::warn!("couldn't save the profile list: {e}");
                    }
                    blob
                }
                Err(e) => {
                    tracing::error!("couldn't read the profile list, using the main profile: {e}");
                    Blob::default().with_main()
                }
            }
        };
        if blob.profiles.len() <= 1 {
            self.profile_chosen.store(true, Ordering::Relaxed);
            return;
        }
        // Without the question, go straight back to whoever used it last, unless that profile has a PIN.
        let last = blob.profiles.iter().find(|p| p.id == blob.last_used);
        if let Some(rec) = last.filter(|r| !blob.ask_at_launch && r.pin_hash.is_none()) {
            if rec.id == DEFAULT_ID {
                self.profile_chosen.store(true, Ordering::Relaxed);
            } else if let Ok(store) = self.open_profile_store(&rec.id) {
                {
                    let mut p = self.profile.write();
                    *p = ActiveProfile { id: rec.id.clone(), store: Some(store) };
                }
                self.profile_chosen.store(true, Ordering::Relaxed);
                let remember = Settings::load(&self.profile_store().lock()).ok().flatten();
                self.remember_sub_delay.store(remember.is_some_and(|s| s.remember_subtitle_delay), Ordering::Relaxed);
            }
        }
    }

    fn view_of(rec: &Record) -> ProfileView {
        ProfileView {
            id: rec.id.clone(),
            name: rec.name.clone(),
            color: rec.color.clone(),
            has_pin: rec.pin_hash.is_some(),
            is_default: rec.id == DEFAULT_ID,
        }
    }

    /// The profile list for the UI. Reads the database on the calling thread: from async code, use
    /// [`Self::profiles_view_async`].
    pub fn profiles_view(&self) -> ProfilesView {
        let blob = read_blob(&self.store.lock()).unwrap_or_else(|_| Blob::default().with_main());
        self.view_of_blob(&blob)
    }

    /// [`Self::profiles_view`] with the read on the blocking pool.
    pub async fn profiles_view_async(&self) -> ProfilesView {
        let blob = self.blob().await.unwrap_or_else(|_| Blob::default().with_main());
        self.view_of_blob(&blob)
    }

    /// Like [`Self::profiles_view_async`], but fails when the list can't be read instead of showing only the default
    /// profile. For callers that must not mistake that for a profile having been removed.
    pub async fn try_profiles_view_async(&self) -> AppResult<ProfilesView> {
        Ok(self.view_of_blob(&self.blob().await?))
    }

    fn view_of_blob(&self, blob: &Blob) -> ProfilesView {
        let active_id = self.profile.read().id.clone();
        ProfilesView {
            needs_choice: blob.profiles.len() > 1 && !self.profile_chosen.load(Ordering::Relaxed),
            profiles: blob.profiles.iter().map(Self::view_of).collect(),
            active_id,
            ask_at_launch: blob.ask_at_launch,
        }
    }

    /// Check a profile's PIN without switching profiles (used by Kiosk Settings PIN lock).
    pub async fn verify_profile_pin(&self, id: &str, pin: &str) -> AppResult<()> {
        let blob = self.blob().await?;
        let rec = blob.profiles.iter().find(|p| p.id == id).cloned().ok_or_else(|| AppError::not_found("That profile doesn't exist"))?;
        if rec.pin_hash.is_none() {
            return Err(AppError::invalid("That profile doesn't have a PIN"));
        }
        self.verify_pin(&rec, Some(pin)).await
    }

    /// Check a PIN for a profile that has one. Five wrong tries in a row lock the check for 30 seconds.
    ///
    /// Every try is counted as a wrong one before it is hashed, and forgiven if it turns out right: guesses sent at the
    /// same time can't all get in before the first of them is counted.
    async fn verify_pin(&self, rec: &Record, pin: Option<&str>) -> AppResult<()> {
        let (Some(salt), Some(hash)) = (&rec.pin_salt, &rec.pin_hash) else { return Ok(()) };
        // A call without any PIN (a stale view that didn't know the profile has one) isn't a guess, so it isn't counted.
        let Some(pin) = pin else { return Err(AppError::invalid("This profile needs its PIN")) };
        {
            let mut guard = self.pin_guard.lock();
            let tries = guard.by_profile.entry(rec.id.clone()).or_default();
            if tries.failures >= MAX_PIN_TRIES {
                if tries.last_failure.is_some_and(|t| t.elapsed() < LOCKOUT) {
                    return Err(AppError::invalid("Too many wrong PINs. Wait half a minute and try again."));
                }
                tries.failures = 0;
            }
            tries.failures += 1;
            tries.last_failure = Some(Instant::now());
        }
        if valid_pin(pin) && same(&hash_pin_blocking(salt.clone(), pin.to_owned()).await?, hash) {
            self.pin_guard.lock().by_profile.remove(&rec.id);
            Ok(())
        } else {
            Err(AppError::invalid("That PIN isn't right"))
        }
    }

    /// Switch to a profile (asking for its PIN if it has one). Whatever is playing is stopped and its progress saved first.
    pub async fn select_profile(&self, id: &str, pin: Option<String>) -> AppResult<ProfilesView> {
        let blob = self.blob().await?;
        let rec = blob.profiles.iter().find(|p| p.id == id).cloned().ok_or_else(|| AppError::not_found("That profile doesn't exist"))?;
        let already = self.profile.read().id == id;
        // Staying on the profile that is already open doesn't need its PIN again, but the first choice at launch does.
        if !(already && self.profile_chosen.load(Ordering::Relaxed)) {
            self.verify_pin(&rec, pin.as_deref()).await?;
        }
        if !already {
            let _ = self.stop().await; // saves progress to the profile that was watching
            let store = if id == DEFAULT_ID { None } else { Some(self.open_profile_store_blocking(id).await?) };
            {
                let mut p = self.profile.write();
                *p = ActiveProfile { id: id.to_owned(), store };
            }
            let settings = self.settings().await.unwrap_or_default();
            self.remember_sub_delay.store(settings.remember_subtitle_delay, Ordering::Relaxed);
            self.forget_subtitle_language();
            self.forget_last_source_note();
            self.clear_streams_view();
        }
        self.profile_chosen.store(true, Ordering::Relaxed);
        let last_used = id.to_owned();
        self.update_blob(move |blob, _| {
            blob.last_used = last_used;
            Ok(())
        })
        .await?;
        self.emit(AppEvent::ProfileChanged);
        self.emit(AppEvent::LibraryChanged);
        self.emit(AppEvent::SettingsChanged);
        Ok(self.profiles_view_async().await)
    }

    /// Add a profile. Its settings start as a copy of the default profile's (so audio, buffering and the like
    /// carry over), then are its own.
    pub async fn create_profile(&self, name: &str, color: Option<String>, pin: Option<String>) -> AppResult<ProfileView> {
        let name = clean_name(name)?;
        self.blob().await?.room_for(&name)?;
        if pin.as_deref().is_some_and(|p| !valid_pin(p)) {
            return Err(AppError::invalid("A PIN is 4 to 8 digits"));
        }
        let id = random_hex(4);
        let store = self.open_profile_store_blocking(&id).await?;
        let seed: Option<serde_json::Value> = self.db(|s| s.get_pref("settings")).await.ok().flatten();
        if let Some(seed) = seed {
            let _ = Self::run_on(store, move |s| s.set_pref("settings", &seed, false)).await;
        }
        let (pin_salt, pin_hash) = match pin {
            Some(p) => {
                let salt = random_hex(16);
                let hash = hash_pin_blocking(salt.clone(), p).await?;
                (Some(salt), Some(hash))
            }
            None => (None, None),
        };
        let new = id.clone();
        let added = self
            .update_blob(move |blob, s| {
                // Checked again: the list may have changed while the store was opening and the PIN hashed.
                blob.room_for(&name)?;
                let color = color.as_deref().and_then(clean_color).unwrap_or_else(|| blob.next_color());
                let created_at = chrono::Utc::now().to_rfc3339();
                let mut rec = Record { id: new, name, color, pin_salt, pin_hash, created_at, updated_at: None };
                queue_change(s, &mut rec, false);
                let view = Self::view_of(&rec);
                blob.profiles.push(rec);
                Ok(view)
            })
            .await;
        if added.is_err() {
            self.remove_profile_files(&id).await;
        }
        let view = added?;
        self.sync_poke();
        self.emit(AppEvent::ProfileChanged);
        Ok(view)
    }

    pub async fn update_profile(&self, id: &str, name: Option<String>, color: Option<String>) -> AppResult<ProfileView> {
        let new_name = name.as_deref().map(clean_name).transpose()?;
        let id = id.to_owned();
        let view = self
            .update_blob(move |blob, s| {
                if new_name.as_ref().is_some_and(|n| blob.profiles.iter().any(|p| p.id != id && p.name.eq_ignore_ascii_case(n))) {
                    return Err(AppError::invalid("There's already a profile with that name"));
                }
                let rec = blob.find(&id)?;
                if let Some(n) = new_name {
                    rec.name = n;
                }
                if let Some(c) = color.as_deref().and_then(clean_color) {
                    rec.color = c;
                }
                // The main profile's name and color stay on this device: every install has its own "default" profile.
                if id != DEFAULT_ID {
                    queue_change(s, rec, false);
                }
                Ok(Self::view_of(rec))
            })
            .await?;
        self.sync_poke();
        self.emit(AppEvent::ProfileChanged);
        Ok(view)
    }

    /// Set, change or (with `new_pin: None`) remove a profile's PIN. Changing or removing one needs the current PIN.
    pub async fn set_profile_pin(&self, id: &str, new_pin: Option<String>, current_pin: Option<String>) -> AppResult<ProfileView> {
        if new_pin.as_deref().is_some_and(|p| !valid_pin(p)) {
            return Err(AppError::invalid("A PIN is 4 to 8 digits"));
        }
        let checked = self.blob().await?.find(id)?.clone();
        self.verify_pin(&checked, current_pin.as_deref()).await?;
        let (pin_salt, pin_hash) = match new_pin {
            Some(p) => {
                let salt = random_hex(16);
                let hash = hash_pin_blocking(salt.clone(), p).await?;
                (Some(salt), Some(hash))
            }
            None => (None, None),
        };
        let view = self
            .update_blob(move |blob, _| {
                let rec = blob.find_with_pin_of(&checked)?;
                rec.pin_salt = pin_salt;
                rec.pin_hash = pin_hash;
                Ok(Self::view_of(rec))
            })
            .await?;
        self.emit(AppEvent::ProfileChanged);
        Ok(view)
    }

    /// Delete a profile and everything in it (its history, saved titles and settings). The default profile can't be
    /// deleted, and neither can the one in use.
    pub async fn delete_profile(&self, id: &str, pin: Option<String>) -> AppResult<ProfilesView> {
        if id == DEFAULT_ID {
            return Err(AppError::invalid("The main profile can't be deleted"));
        }
        if self.profile.read().id == id {
            return Err(AppError::invalid("Switch to another profile before deleting this one"));
        }
        let checked = self.blob().await?.find(id)?.clone();
        self.verify_pin(&checked, pin.as_deref()).await?;
        self.update_blob(move |blob, s| {
            // Removing it removes it on the account's other devices too (with a server that keeps profiles apart).
            queue_change(s, blob.find_with_pin_of(&checked)?, true);
            blob.remove(&checked.id);
            Ok(())
        })
        .await?;
        self.sync_poke();
        self.profile_path(id)?;
        self.remove_profile_files(id).await;
        self.emit(AppEvent::ProfileChanged);
        Ok(self.profiles_view_async().await)
    }

    pub async fn set_ask_at_launch(&self, ask: bool) -> AppResult<ProfilesView> {
        self.update_blob(move |blob, _| {
            blob.ask_at_launch = ask;
            Ok(())
        })
        .await?;
        Ok(self.profiles_view_async().await)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use nimbus_domain::{MediaId, MediaSummary, MediaType};
    use nimbus_playback::*;

    /// A player that does nothing, for tests that only need the core.
    pub(crate) struct Silent;
    impl Player for Silent {
        fn prepare(&self, _: MediaSource) -> Result<(), PlayerError> {
            Ok(())
        }
        fn play(&self) -> Result<(), PlayerError> {
            Ok(())
        }
        fn pause(&self) -> Result<(), PlayerError> {
            Ok(())
        }
        fn seek(&self, _: i64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn select_audio_track(&self, _: i64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn select_subtitle_track(&self, _: Option<i64>) -> Result<(), PlayerError> {
            Ok(())
        }
        fn set_subtitle_delay(&self, _: i64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn set_volume(&self, _: f64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn set_muted(&self, _: bool) -> Result<(), PlayerError> {
            Ok(())
        }
        fn stop(&self) -> Result<(), PlayerError> {
            Ok(())
        }
        fn snapshot(&self) -> PlayerSnapshot {
            PlayerSnapshot::default()
        }
    }

    fn summary(id: &str) -> MediaSummary {
        MediaSummary {
            id: MediaId::from_stremio(id).unwrap(),
            media_type: MediaType::Movie,
            name: format!("Title {id}"),
            poster: None,
            poster_shape: Default::default(),
            release_info: None,
            rating: None,
            genres: vec![],
            description: None,
            provider_id: "p".into(),
            alternate_ids: vec![],
            epg_now: None,
            epg_next: None,
        }
    }

    pub(crate) fn silent() -> Arc<dyn Player> {
        Arc::new(Silent)
    }

    pub(crate) async fn core() -> Arc<AppCore> {
        AppCore::start_in_memory(|_| silent()).await.unwrap()
    }

    #[tokio::test]
    async fn an_unreadable_profile_list_is_kept_and_reported() {
        let dir = std::env::temp_dir().join(format!("nimbus-test-{}", uuid::Uuid::new_v4()));
        let start = || AppCore::start(&dir, |_| silent());
        let core = start().await.unwrap();
        core.create_profile("Kids", None, Some("1234".into())).await.unwrap();
        drop(core);

        // One damaged character.
        let db = rusqlite::Connection::open(dir.join("nimbus.db")).unwrap();
        let stored =
            || db.query_row("SELECT value_json FROM user_preferences WHERE key = 'profiles'", [], |r| r.get::<_, String>(0)).unwrap();
        let write = |v: &str| db.execute("UPDATE user_preferences SET value_json = ?1 WHERE key = 'profiles'", [v]).unwrap();
        let good = stored();
        let damaged = good.replacen('[', "#", 1);
        write(&damaged);

        let core = start().await.unwrap();
        assert_eq!(core.active_profile_id(), DEFAULT_ID, "the app still opens");
        let e = core.try_profiles_view_async().await.unwrap_err();
        assert!(e.code == ErrorCode::Storage && e.message.contains("Nothing was deleted"), "{}", e.message);
        assert!(core.create_profile("New", None, None).await.is_err());
        assert!(core.set_ask_at_launch(false).await.is_err());
        assert_eq!(stored(), damaged, "neither starting nor an edit saves over it");
        drop(core);

        // Readable again: everyone is back, PIN included.
        write(&good);
        let core = start().await.unwrap();
        let view = core.try_profiles_view_async().await.unwrap();
        assert!(view.profiles.iter().any(|p| p.name == "Kids" && p.has_pin));
        drop((core, db));
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn favorite_names(core: &AppCore) -> Vec<String> {
        core.library().await.unwrap().favorites.into_iter().map(|m| m.name).collect()
    }

    #[tokio::test]
    async fn a_title_saved_in_another_profile_opens_offline() {
        let core = core().await;
        let other = core.create_profile("Other", None, None).await.unwrap();
        core.select_profile(&other.id, None).await.unwrap();
        let id = MediaId::new("imdb", "tt1").unwrap();
        let saved = MediaSummary {
            id: id.clone(),
            media_type: MediaType::Movie,
            name: "Saved".into(),
            poster: None,
            poster_shape: Default::default(),
            release_info: None,
            rating: None,
            genres: vec![],
            description: None,
            provider_id: "gone".into(),
            alternate_ids: vec![],
            epg_now: None,
            epg_next: None,
        };
        core.pdb(move |s| s.set_favorite(&saved, true)).await.unwrap();
        // No add-on is installed and nothing is cached.
        let view = core.details(MediaType::Movie, &id, None).await.unwrap();
        assert!(view.offline && view.favorite);
        assert_eq!(view.details.name, "Saved");
    }

    #[test]
    fn pins_are_checked_and_ids_cannot_escape_the_profiles_folder() {
        assert!(valid_pin("1234") && valid_pin("12345678"));
        for bad in ["", "123", "123456789", "12a4", "١٢٣٤", " 1234"] {
            assert!(!valid_pin(bad), "{bad:?}");
        }
        assert!(hash_pin("salt", "1234") != hash_pin("salt", "1235"));
        assert!(hash_pin("a", "1234") != hash_pin("b", "1234"), "salted");
        assert!(
            safe_id("a1b2c3d4")
                && !safe_id("../x")
                && !safe_id("a/b")
                && !safe_id("")
                && !safe_id("A")
                && safe_id("a-b_c")
                && safe_id(&"a".repeat(64))
                && !safe_id(&"a".repeat(65))
        );
        assert_eq!(clean_color("#ffd400").as_deref(), Some("#FFD400"));
        assert!(clean_color("red").is_none() && clean_color("#12345").is_none());
        assert!(clean_name("  ").is_err() && clean_name(&"x".repeat(25)).is_err() && clean_name("Kids").is_ok());
    }

    #[tokio::test]
    async fn ratings_and_collections_belong_to_the_profile_and_queue_for_sync() {
        let core = core().await;
        assert!(core.collections_list().await.unwrap().is_empty());
        assert!(core.ratings_list().await.unwrap().is_empty());
        let outbox_before = core.status().await.unwrap().outbox_pending;

        let col = core.collection_create("Favorites Plus").await.unwrap();
        let m = summary("tt1");
        assert!(core.collection_toggle_item(&col.id, MediaType::Movie, &m.id, Some(m.clone())).await.unwrap());
        core.rating_set(MediaType::Movie, &m.id, Some(4), Some(m.clone())).await.unwrap();

        assert_eq!(core.collections_list().await.unwrap()[0].items.len(), 1);
        assert_eq!(core.ratings_list().await.unwrap()[0].stars, 4);
        assert!(core.status().await.unwrap().outbox_pending > outbox_before, "queued for sync");

        let kid = core.create_profile("Kid", None, None).await.unwrap();
        core.select_profile(&kid.id, None).await.unwrap();
        assert!(core.collections_list().await.unwrap().is_empty(), "another profile doesn't see them");
        assert!(core.ratings_list().await.unwrap().is_empty(), "another profile doesn't see ratings");
        assert!(core.collection_create("   ").await.is_err(), "name must not be empty");
        assert!(core.rating_set(MediaType::Movie, &m.id.clone(), Some(6), Some(m)).await.is_err(), "stars must be 1..=5");
    }

    #[tokio::test]
    async fn each_profile_has_its_own_library_and_its_own_sync_queue() {
        let core = core().await;
        let view = core.profiles_view();
        assert_eq!((view.profiles.len(), view.needs_choice, view.active_id.as_str()), (1, false, DEFAULT_ID));
        core.pdb(|s| s.set_favorite(&summary("tt1"), true)).await.unwrap();
        let outbox_before = core.status().await.unwrap().outbox_pending;

        let kid = core.create_profile("Kid", None, None).await.unwrap();
        assert!(!kid.has_pin && !kid.is_default);
        core.select_profile(&kid.id, None).await.unwrap();
        assert!(favorite_names(&core).await.is_empty(), "a new profile starts empty");
        core.pdb(|s| s.set_favorite(&summary("tt2"), true)).await.unwrap();
        core.pdb(|s| s.save_progress(&summary("tt2"), "", None, 30_000, 100_000).map(|_| ())).await.unwrap();
        assert_eq!(favorite_names(&core).await, vec!["Title tt2"]);
        assert_eq!(core.library().await.unwrap().continue_watching.len(), 1);
        assert_eq!(
            core.status().await.unwrap().outbox_pending,
            outbox_before + 1,
            "only the new profile's entry in the profile list joins the main queue"
        );
        let kid_queue = AppCore::run_on(core.store_for_profile(&kid.id).unwrap(), |s| s.pending_outbox(50)).await.unwrap();
        assert!(kid_queue.iter().any(|e| e.payload["mediaId"] == "imdb:tt2"), "the profile's changes wait in its own queue");
        assert!(kid_queue.iter().all(|e| e.payload["mediaId"] != "imdb:tt1"));

        core.select_profile(DEFAULT_ID, None).await.unwrap();
        assert_eq!(favorite_names(&core).await, vec!["Title tt1"], "the main profile never saw the other one's titles");
        assert!(core.library().await.unwrap().continue_watching.is_empty());
    }

    #[tokio::test]
    async fn settings_start_as_a_copy_then_belong_to_the_profile() {
        let core = core().await;
        let mut s = core.settings().await.unwrap();
        s.theme = crate::Theme::Light;
        s.audio_downmix = true;
        core.set_settings(s).await.unwrap();
        let outbox = core.status().await.unwrap().outbox_pending;

        let p = core.create_profile("Guest", Some("#112233".into()), None).await.unwrap();
        assert_eq!(p.color, "#112233");
        core.select_profile(&p.id, None).await.unwrap();
        let mut g = core.settings().await.unwrap();
        assert!(g.audio_downmix && g.theme == crate::Theme::Light, "copied from the main profile when created");
        g.theme = crate::Theme::System;
        core.set_settings(g).await.unwrap();
        assert_eq!(core.status().await.unwrap().outbox_pending, outbox + 1, "the profile's settings don't join the main queue");
        let queued = AppCore::run_on(core.store_for_profile(&p.id).unwrap(), |s| s.pending_outbox(50)).await.unwrap();
        assert!(queued.iter().any(|e| e.entity_type == "preference"), "they wait in the profile's own queue");

        core.select_profile(DEFAULT_ID, None).await.unwrap();
        assert_eq!(core.settings().await.unwrap().theme, crate::Theme::Light, "the main profile's settings were left alone");
    }

    #[tokio::test]
    async fn a_pin_is_required_and_wrong_guesses_are_limited() {
        let core = core().await;
        assert!(core.create_profile("Short", None, Some("12".into())).await.is_err());
        let p = core.create_profile("Locked", None, Some("2468".into())).await.unwrap();
        assert!(p.has_pin);
        assert!(core.select_profile(&p.id, None).await.is_err(), "no PIN given");
        assert!(core.select_profile(&p.id, Some("1111".into())).await.is_err());
        assert!(core.profiles_view().active_id == DEFAULT_ID, "a failed attempt changes nothing");
        core.select_profile(&p.id, Some("2468".into())).await.unwrap();
        assert_eq!(core.profiles_view().active_id, p.id);

        // Changing or removing the PIN needs the current one.
        assert!(core.set_profile_pin(&p.id, None, None).await.is_err());
        assert!(core.set_profile_pin(&p.id, None, Some("9999".into())).await.is_err());
        assert!(!core.set_profile_pin(&p.id, None, Some("2468".into())).await.unwrap().has_pin);
        assert!(
            core.set_profile_pin(&p.id, Some("1357".into()), None).await.unwrap().has_pin,
            "setting one on an open profile needs nothing"
        );
    }

    #[tokio::test]
    async fn five_wrong_pins_in_a_row_lock_the_check_for_a_while() {
        let core = core().await;
        let p = core.create_profile("Locked", None, Some("2468".into())).await.unwrap();
        for _ in 0..5 {
            assert!(core.select_profile(&p.id, Some("0000".into())).await.is_err());
        }
        let e = core.select_profile(&p.id, Some("2468".into())).await.unwrap_err();
        assert!(e.message.contains("Too many"), "even the right PIN waits: {}", e.message);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn guesses_sent_at_the_same_time_cant_pass_the_limit() {
        let core = core().await;
        let p = core.create_profile("Locked", None, Some("2468".into())).await.unwrap();
        let guesses = (0..40).map(|i| {
            let (core, id) = (core.clone(), p.id.clone());
            tokio::spawn(async move { core.verify_profile_pin(&id, &format!("{i:04}")).await.unwrap_err().message })
        });
        let answers = futures::future::join_all(guesses).await;
        let checked = answers.into_iter().filter(|a| a.as_ref().unwrap().contains("isn't right")).count();
        assert_eq!(checked, MAX_PIN_TRIES as usize, "only the allowed tries were compared with the PIN");
        assert!(core.verify_profile_pin(&p.id, "2468").await.unwrap_err().message.contains("Too many"));
    }

    #[tokio::test]
    async fn a_right_pin_forgives_the_wrong_ones_before_it() {
        let core = core().await;
        let p = core.create_profile("Locked", None, Some("2468".into())).await.unwrap();
        for _ in 0..3 {
            for _ in 0..4 {
                assert!(core.verify_profile_pin(&p.id, "0000").await.is_err());
            }
            core.verify_profile_pin(&p.id, "2468").await.unwrap();
        }
    }

    /// The test's runtime has one thread, so the ticker only moves while the check has let go of it.
    #[tokio::test]
    async fn checking_a_pin_leaves_the_async_worker_free() {
        let core = core().await;
        let p = core.create_profile("Locked", None, Some("2468".into())).await.unwrap();
        let rec = core.blob().await.unwrap().find(&p.id).unwrap().clone();
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let other = tokio::spawn({
            let ran = ran.clone();
            async move { ran.store(true, Ordering::SeqCst) }
        });
        core.verify_pin(&rec, Some("2468")).await.unwrap();
        assert!(ran.load(Ordering::SeqCst), "another task got to run while the PIN was hashed");
        other.await.unwrap();
    }

    /// Runs `work` while another thread is busy with the database, and expects the runtime's only thread to be able to do
    /// something else meanwhile. (Work that waits for the database on that thread holds everything up until it's free.)
    async fn waits_off_the_worker<T>(core: &Arc<AppCore>, what: &str, work: impl Future<Output = T>) -> T {
        let (busy_tx, busy) = std::sync::mpsc::channel();
        let (free, freed) = std::sync::mpsc::channel::<()>();
        let store = core.store.clone();
        let holder = std::thread::spawn(move || {
            let _db = store.lock();
            busy_tx.send(()).unwrap();
            freed.recv_timeout(std::time::Duration::from_secs(2)).is_ok()
        });
        busy.recv().unwrap();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            let _ = free.send(());
        });
        let done = work.await;
        assert!(holder.join().unwrap(), "{what} held up the async worker");
        done
    }

    #[tokio::test]
    async fn waiting_for_the_database_leaves_the_async_worker_free() {
        let core = core().await;
        core.remember_sub_delay.store(true, Ordering::Relaxed);
        *core.sub_delay_lang.lock() = Some("en".into());

        let view = waits_off_the_worker(&core, "the profile list", core.profiles_view_async()).await;
        assert_eq!(view.profiles.len(), 1);
        waits_off_the_worker(&core, "reloading the add-ons", core.reload_providers_async()).await.unwrap();
        waits_off_the_worker(&core, "the codec notes", core.compat_entries_async()).await;
        waits_off_the_worker(&core, "the playback status", core.local_playback_status()).await.unwrap();
        waits_off_the_worker(&core, "a subtitle nudge", core.set_subtitle_delay_async(250)).await.unwrap();
        for cmd in ["profiles_list", "compat_list"] {
            waits_off_the_worker(&core, cmd, crate::commands::dispatch(&core, cmd, &serde_json::json!({}))).await.unwrap();
        }
        let nudge = serde_json::json!({ "delayMs": 500 });
        waits_off_the_worker(&core, "player_sub_delay", crate::commands::dispatch(&core, "player_sub_delay", &nudge)).await.unwrap();
        let saved = core.db(|s| s.get_pref::<std::collections::BTreeMap<String, i64>>("subtitle_delays")).await.unwrap().unwrap();
        assert_eq!(saved.get("en"), Some(&500), "the last nudge was remembered");
    }

    #[tokio::test]
    async fn wrong_pins_for_one_profile_dont_lock_another() {
        let core = core().await;
        let kid = core.create_profile("Kid", None, Some("1111".into())).await.unwrap();
        let parent = core.create_profile("Parent", None, Some("2468".into())).await.unwrap();
        for _ in 0..5 {
            assert!(core.select_profile(&kid.id, Some("0000".into())).await.is_err());
        }
        assert!(core.select_profile(&kid.id, Some("1111".into())).await.unwrap_err().message.contains("Too many"));
        core.select_profile(&parent.id, Some("2468".into())).await.unwrap();
        assert_eq!(core.profiles_view().active_id, parent.id, "the other profile opens normally");
    }

    #[tokio::test]
    async fn asking_without_a_pin_isnt_a_wrong_guess() {
        let core = core().await;
        let p = core.create_profile("Locked", None, Some("2468".into())).await.unwrap();
        // No PIN at all (e.g. a screen that didn't know the profile has one) is answered "needs its PIN", uncounted.
        for _ in 0..10 {
            let e = core.select_profile(&p.id, None).await.unwrap_err();
            assert!(e.message.contains("needs its PIN"), "{}", e.message);
        }
        for _ in 0..4 {
            assert!(core.select_profile(&p.id, Some("0000".into())).await.is_err());
        }
        core.select_profile(&p.id, Some("2468".into())).await.unwrap();
        assert_eq!(core.profiles_view().active_id, p.id, "4 real wrong guesses, still under the limit");
    }

    #[tokio::test]
    async fn profiles_can_be_renamed_and_deleted_but_not_the_main_or_active_one() {
        let core = core().await;
        let a = core.create_profile("Alex", None, None).await.unwrap();
        assert!(core.create_profile("alex", None, None).await.is_err(), "names are unique, ignoring case");
        let renamed = core.update_profile(&a.id, Some("Alexandra".into()), Some("#ff0000".into())).await.unwrap();
        assert_eq!((renamed.name.as_str(), renamed.color.as_str()), ("Alexandra", "#FF0000"));
        assert!(core.delete_profile(DEFAULT_ID, None).await.is_err());
        core.select_profile(&a.id, None).await.unwrap();
        core.pdb(|s| s.set_favorite(&summary("tt3"), true)).await.unwrap();
        assert!(core.delete_profile(&a.id, None).await.is_err(), "can't delete the profile in use");
        let file = core.profile_path(&a.id).unwrap();
        assert!(file.exists());
        core.select_profile(DEFAULT_ID, None).await.unwrap();
        let left = core.delete_profile(&a.id, None).await.unwrap();
        assert_eq!(left.profiles.len(), 1);
        assert!(!file.exists(), "its data is gone with it");
        for n in (0..MAX_PROFILES).map(|i| format!("P{i}")) {
            let _ = core.create_profile(&n, None, None).await;
        }
        assert!(core.create_profile("One too many", None, None).await.is_err());
    }

    #[tokio::test]
    async fn the_app_asks_who_is_watching_after_a_restart_unless_told_not_to() {
        let dir = std::env::temp_dir().join(format!("nimbus-profiles-{}", uuid::Uuid::new_v4()));
        let kid_id;
        {
            let core = AppCore::start(&dir, |_| Arc::new(Silent)).await.unwrap();
            kid_id = core.create_profile("Kid", None, None).await.unwrap().id;
            core.select_profile(&kid_id, None).await.unwrap();
            core.pdb(|s| s.set_favorite(&summary("tt9"), true)).await.unwrap();
        }
        {
            let core = AppCore::start(&dir, |_| Arc::new(Silent)).await.unwrap();
            let v = core.profiles_view();
            assert!(v.needs_choice && v.ask_at_launch && v.active_id == DEFAULT_ID, "two profiles: ask first");
            core.select_profile(&kid_id, None).await.unwrap();
            assert_eq!(favorite_names(&core).await, vec!["Title tt9"], "the profile's data was kept");
            assert!(!core.profiles_view().needs_choice);
            core.set_ask_at_launch(false).await.unwrap();
        }
        {
            let core = AppCore::start(&dir, |_| Arc::new(Silent)).await.unwrap();
            let v = core.profiles_view();
            assert!(!v.needs_choice && v.active_id == kid_id, "straight back to whoever used it last");
            assert_eq!(favorite_names(&core).await, vec!["Title tt9"]);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
