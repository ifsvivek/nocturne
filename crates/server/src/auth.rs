//! Users (Argon2id, same parameters as the gateway), their roles ([`crate::perm`]), session tokens and named API keys. Tokens are 256 random bits; only their SHA-256 is stored; every one is revocable. The unix-socket peer with the server's uid is the local admin ([`Caller::Local`], an owner) and needs none.
use crate::db::Res;
use crate::perm::{Perm, Perms};
use crate::rec;
use crate::state::{Shared, now};
use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserRec {
    pub id: u64,
    pub name: String,
    /// Argon2id PHC string.
    pub hash: String,
    /// Before roles: true for the admin. Read once to give old users a role ([`UserRec::roles`]), never written again.
    #[serde(default, rename = "admin", skip_serializing)]
    pub legacy_admin: bool,
    pub created: u64,
    /// Role keys ([`RoleRec::key`]). Never empty once stored.
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub disabled: bool,
    /// The user's id towards Jellyfin apps (32 hex digits), stable for the account's life.
    #[serde(default)]
    pub gw_id: String,
    #[serde(default)]
    pub access: LibAccess,
    /// Highest age rating they may see through the gateway; `None` = no limit.
    #[serde(default)]
    pub max_age: Option<u32>,
    /// "Allow unrated items" (movies and series without a known age rating); `None`: the default of [`UserRec::allows_unrated`].
    #[serde(default)]
    pub allow_unrated: Option<bool>,
    /// Tags that hide titles from them in Jellyfin apps (the `.nfo` tags of local items), lower case.
    #[serde(default)]
    pub blocked_tags: Vec<String>,
    /// When not empty: only titles with one of these tags (see [`crate::auth::clean_tags`]).
    #[serde(default)]
    pub allowed_tags: Vec<String>,
    /// Requests per 7 days; `None` = no limit.
    #[serde(default)]
    pub request_quota: Option<u32>,
    #[serde(default)]
    pub last_login: u64,
}

impl UserRec {
    /// Its roles; a user stored before roles gets Owner (the admin) or Member.
    pub fn roles(&self) -> Vec<String> {
        if self.roles.is_empty() {
            vec![crate::perm::legacy_role(self.legacy_admin).to_string()]
        } else {
            self.roles.clone()
        }
    }
    /// Unrated movies and series are shown unless the user chose otherwise; by default not to Restricted / Kids users or anyone with a parental limit.
    pub fn allows_unrated(&self) -> bool {
        self.allow_unrated.unwrap_or_else(|| {
            self.max_age.is_none() && !self.roles().iter().any(|r| r == crate::perm::RESTRICTED)
        })
    }
    pub fn owner(&self) -> bool {
        self.roles().iter().any(|r| r == crate::perm::OWNER)
    }
}

/// A tag list as stored: trimmed, lower case, no duplicates, at most 100 of at most 64 characters.
pub fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for t in tags {
        let t = t.trim().to_lowercase();
        if !t.is_empty() && t.chars().count() <= 64 && !out.contains(&t) && out.len() < 100 {
            out.push(t);
        }
    }
    out
}

/// Which libraries a user sees through the gateway: everything, or the listed library-manager folders, Jellyfin sources (ids of the `sources` module) and gateway folders (`[gateway] local` ids).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibAccess {
    pub all: bool,
    pub libraries: Vec<u64>,
    pub sources: Vec<u64>,
    pub folders: Vec<u32>,
}

impl Default for LibAccess {
    fn default() -> Self {
        Self {
            all: true,
            libraries: vec![],
            sources: vec![],
            folders: vec![],
        }
    }
}

/// A role: a named set of permissions. Built-in ones are seeded at start ([`migrate`]) and cannot be deleted; Owner cannot be edited and always has every permission.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleRec {
    pub id: u64,
    /// Stable key users refer to (`owner`, `admin`, ..., `custom-<n>`).
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub perms: Vec<String>,
    #[serde(default)]
    pub builtin: bool,
}

impl RoleRec {
    pub fn perms(&self) -> Perms {
        if self.key == crate::perm::OWNER {
            Perms::all()
        } else {
            Perms::parse(&self.perms)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenKind {
    Session,
    ApiKey,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenRec {
    pub id: u64,
    pub user: u64,
    pub kind: TokenKind,
    /// SHA-256 of the token, hex.
    pub hash: String,
    /// Client (sessions) or the key's name (API keys).
    pub name: String,
    pub created: u64,
    pub last_used: u64,
}

rec!(UserRec, "users");
rec!(TokenRec, "tokens");
rec!(RoleRec, "roles");

/// Who is calling; handlers take `Extension<Caller>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The unix socket, same uid as the server: an owner.
    Local,
    User {
        user: u64,
        name: String,
        perms: Perms,
        owner: bool,
        token: u64,
        kind: TokenKind,
    },
}

impl Caller {
    pub fn name(&self) -> &str {
        match self {
            Self::Local => "local",
            Self::User { name, .. } => name,
        }
    }
    pub fn perms(&self) -> Perms {
        match self {
            Self::Local => Perms::all(),
            Self::User { perms, .. } => *perms,
        }
    }
    pub fn has(&self, p: Perm) -> bool {
        self.perms().has(p)
    }
    pub fn owner(&self) -> bool {
        matches!(self, Self::Local | Self::User { owner: true, .. })
    }
    /// The user id; `None` for the local admin.
    pub fn user(&self) -> Option<u64> {
        match self {
            Self::Local => None,
            Self::User { user, .. } => Some(*user),
        }
    }
}

pub fn roles(sh: &Shared) -> Vec<RoleRec> {
    sh.db.all::<RoleRec>().unwrap_or_default()
}

/// What a user may do: the union of their roles' permissions, and whether one of them is Owner.
pub fn perms_of(roles: &[RoleRec], u: &UserRec) -> (Perms, bool) {
    if u.owner() {
        return (Perms::all(), true);
    }
    let keys = u.roles();
    let p = roles
        .iter()
        .filter(|r| keys.contains(&r.key))
        .fold(Perms::NONE, |p, r| p.union(r.perms()));
    (p, false)
}

/// Seed missing built-in roles; give users from before roles their role and a gateway id. Idempotent; runs at start.
pub fn migrate(sh: &Shared) -> Res<()> {
    let have = roles(sh);
    for (key, name, desc, perms) in crate::perm::builtin() {
        if !have.iter().any(|r| r.key == key) {
            sh.db.put(&mut RoleRec {
                id: 0,
                key: key.into(),
                name: name.into(),
                description: desc.into(),
                perms: perms.ids(),
                builtin: true,
            })?;
        }
    }
    for mut u in sh.db.all::<UserRec>()? {
        if u.roles.is_empty() || u.gw_id.is_empty() {
            save_user(sh, &mut u)?;
        }
    }
    Ok(())
}

/// Store a user, filling what older records lack (roles, gateway id).
pub fn save_user(sh: &Shared, u: &mut UserRec) -> Res<u64> {
    u.roles = u.roles();
    if u.gw_id.is_empty() {
        u.gw_id = random_hex().chars().take(32).collect();
    }
    sh.db.put(u)
}

pub fn random_hex() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("the system random source works");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn sha256_hex(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

pub fn hash_password(pw: &str) -> String {
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).expect("the system random source works");
    let salt = SaltString::encode_b64(&salt).expect("16 bytes is a valid salt");
    Argon2::default()
        .hash_password(pw.as_bytes(), &salt)
        .expect("argon2 hashes a short password")
        .to_string()
}

fn verify_hash(hash: &str, pw: &str) -> bool {
    PasswordHash::new(hash)
        .is_ok_and(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
}

pub fn check_password(pw: &str) -> Res<()> {
    if pw.chars().count() < 8 {
        return Err("the password needs at least 8 characters".into());
    }
    Ok(())
}

pub fn check_name(sh: &Shared, name: &str, except: u64) -> Res<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err("a user name of 1 to 64 characters is needed".into());
    }
    if sh
        .db
        .all::<UserRec>()?
        .iter()
        .any(|u| u.id != except && u.name.eq_ignore_ascii_case(name))
    {
        return Err("that user name is taken".into());
    }
    Ok(name.into())
}

pub fn setup_needed(sh: &Shared) -> bool {
    sh.db.all::<UserRec>().map_or(true, |u| u.is_empty())
}

pub async fn hash_async(pw: &str) -> Res<String> {
    let pw = pw.to_string();
    tokio::task::spawn_blocking(move || hash_password(&pw))
        .await
        .map_err(|e| e.to_string())
}

/// A new user with these roles (the first-run account gets Owner).
pub async fn create_user(sh: &Shared, name: &str, pw: &str, roles: Vec<String>) -> Res<UserRec> {
    let name = check_name(sh, name, 0)?;
    check_password(pw)?;
    let mut u = UserRec {
        id: 0,
        name,
        hash: hash_async(pw).await?,
        legacy_admin: false,
        created: now(),
        roles,
        disabled: false,
        gw_id: String::new(),
        access: LibAccess::default(),
        max_age: None,
        allow_unrated: None,
        blocked_tags: vec![],
        allowed_tags: vec![],
        request_quota: None,
        last_login: 0,
    };
    save_user(sh, &mut u)?;
    Ok(u)
}

/// The enabled user with that name and password. Argon2 runs off the async threads.
pub async fn verify(sh: &Shared, name: &str, pw: &str) -> Option<UserRec> {
    let u = sh
        .db
        .all::<UserRec>()
        .ok()?
        .into_iter()
        .find(|u| u.name.eq_ignore_ascii_case(name.trim()));
    // Hash anyway when the user is unknown, so timing does not tell names apart.
    let (hash, pw) = (u.as_ref().map(|u| u.hash.clone()), pw.to_string());
    let ok = tokio::task::spawn_blocking(move || match hash {
        Some(h) => verify_hash(&h, &pw),
        None => {
            let _ = hash_password(&pw);
            false
        }
    })
    .await
    .unwrap_or(false);
    u.filter(|u| ok && !u.disabled)
}

pub async fn set_password(sh: &Shared, user: u64, pw: &str) -> Res<()> {
    check_password(pw)?;
    let mut u = sh.db.get::<UserRec>(user)?.ok_or("no such user")?;
    u.hash = hash_async(pw).await?;
    save_user(sh, &mut u)?;
    Ok(())
}

/// A new token; returns it (shown once) and its record.
pub fn mint(sh: &Shared, user: u64, kind: TokenKind, name: &str) -> Res<(String, TokenRec)> {
    let token = format!(
        "{}{}",
        if kind == TokenKind::Session {
            "nst_"
        } else {
            "nsk_"
        },
        random_hex()
    );
    let mut r = TokenRec {
        id: 0,
        user,
        kind,
        hash: sha256_hex(&token),
        name: name.chars().take(100).collect(),
        created: now(),
        last_used: now(),
    };
    sh.db.put(&mut r)?;
    Ok((token, r))
}

/// A session unused this long (seconds) is gone; API keys stay until revoked.
pub const SESSION_IDLE: u64 = 30 * 86_400;

/// The caller a presented token stands for; `None` for an unknown, expired or revoked token or a disabled user.
pub fn lookup(sh: &Shared, token: &str) -> Option<Caller> {
    if token.len() < 20 {
        return None;
    }
    let h = sha256_hex(token);
    // ponytail: linear scan of the tokens table; an index by hash when there are thousands.
    let mut t = sh
        .db
        .all::<TokenRec>()
        .ok()?
        .into_iter()
        .find(|t| t.hash == h)?;
    if t.kind == TokenKind::Session && now() > t.last_used + SESSION_IDLE {
        let _ = sh.db.delete::<TokenRec>(&[t.id]);
        return None;
    }
    let u = sh.db.get::<UserRec>(t.user).ok()??;
    if u.disabled {
        return None;
    }
    if now() > t.last_used + 60 {
        t.last_used = now();
        let _ = sh.db.put(&mut t);
    }
    let (perms, owner) = perms_of(&roles(sh), &u);
    Some(Caller::User {
        user: u.id,
        name: u.name,
        perms,
        owner,
        token: t.id,
        kind: t.kind,
    })
}

/// Tokens of a kind, of one user or (`None`) of everyone.
pub fn list(sh: &Shared, kind: TokenKind, user: Option<u64>) -> Res<Vec<TokenRec>> {
    Ok(sh
        .db
        .all::<TokenRec>()?
        .into_iter()
        .filter(|t| t.kind == kind && user.is_none_or(|u| t.user == u))
        .collect())
}

/// Revoke one token of a kind, if it belongs to `user` (`None`: anyone's); false if there was none.
pub fn revoke(sh: &Shared, kind: TokenKind, id: u64, user: Option<u64>) -> Res<bool> {
    match sh.db.get::<TokenRec>(id)? {
        Some(t) if t.kind == kind && user.is_none_or(|u| t.user == u) => {
            sh.db.delete::<TokenRec>(&[id])?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Revoke one user's tokens of a kind (`None`: both kinds).
pub fn revoke_user(sh: &Shared, user: u64, kind: Option<TokenKind>) -> Res<()> {
    let ids: Vec<u64> = sh
        .db
        .all::<TokenRec>()?
        .iter()
        .filter(|t| t.user == user && kind.is_none_or(|k| t.kind == k))
        .map(|t| t.id)
        .collect();
    sh.db.delete::<TokenRec>(&ids)
}

/// `<data>/setup-code`: the one-time code first-run setup over TCP needs (0600, only the owner reads it; `nocturne-server open` puts it in the link). Gone once an admin exists.
pub fn setup_code_path(p: &crate::state::Paths) -> std::path::PathBuf {
    p.data.join("setup-code")
}

pub fn setup_code(p: &crate::state::Paths) -> Option<String> {
    std::fs::read_to_string(setup_code_path(p))
        .ok()
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
}

/// While setup is needed: make the code once (kept across restarts so a printed link stays valid). Otherwise remove a stale one.
pub fn prepare_setup_code(sh: &Shared) -> Res<()> {
    let path = setup_code_path(&sh.paths);
    if !setup_needed(sh) {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    if setup_code(&sh.paths).is_some() {
        return Ok(());
    }
    std::fs::create_dir_all(&sh.paths.data).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&path);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let code: String = random_hex().chars().take(24).collect();
    std::io::Write::write_all(
        &mut o.open(&path).map_err(|e| e.to_string())?,
        code.as_bytes(),
    )
    .map_err(|e| e.to_string())
}

/// The presented code is the waiting one (compared as hashes, so timing tells nothing).
pub fn setup_code_ok(p: &crate::state::Paths, given: Option<&str>) -> bool {
    match (setup_code(p), given) {
        (Some(c), Some(g)) => sha256_hex(&c) == sha256_hex(g.trim()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_from_before_roles_keeps_what_it_could_do() {
        let old: UserRec =
            serde_json::from_str(r#"{"id":1,"name":"a","hash":"x","admin":true,"created":0}"#)
                .unwrap();
        assert!(old.owner() && old.access.all);
        let plain: UserRec =
            serde_json::from_str(r#"{"id":2,"name":"b","hash":"x","admin":false,"created":0}"#)
                .unwrap();
        assert_eq!(plain.roles(), vec!["member"]);
        let text = serde_json::to_string(&old).unwrap();
        assert!(
            !text.contains("\"admin\""),
            "the legacy flag is not written"
        );
    }
}
