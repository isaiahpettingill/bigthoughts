use super::*;
use age::secrecy::SecretString;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const REDIRECT: &str = "http://127.0.0.1:43782/";
fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(err)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}
fn path() -> std::path::PathBuf {
    crate::media::cache_dir().join("google-drive.age")
}

#[derive(Clone)]
pub struct Vault {
    password: SecretString,
    data: Value,
    fingerprint: Option<String>,
}
impl Vault {
    pub fn unlock(password: String) -> Result<Self> {
        if password.is_empty() {
            return Err("Enter a Drive vault password".into());
        }
        let password = SecretString::from(password);
        let (data, fingerprint) = match std::fs::File::open(path()) {
            Ok(f) => {
                let mut b = Vec::new();
                f.take(1024 * 1024 + 1).read_to_end(&mut b).map_err(err)?;
                if b.len() > 1024 * 1024 {
                    return Err("Drive vault too large".into());
                }
                let mut id = age::scrypt::Identity::new(password.clone());
                id.set_max_work_factor(16);
                let plain = age::decrypt(&id, &b)
                    .map_err(|_| "Incorrect Drive vault password or damaged vault")?;
                (
                    serde_json::from_slice(&plain).map_err(err)?,
                    Some(crate::media::digest(&b)),
                )
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (json!({"accounts":{}}), None),
            Err(e) => return Err(err(e)),
        };
        Ok(Self {
            password,
            data,
            fingerprint,
        })
    }
    fn save(&mut self) -> Result<()> {
        let path = path();
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir).map_err(err)?;
        let mut recipient = age::scrypt::Recipient::new(self.password.clone());
        recipient.set_work_factor(16);
        let encrypted = age::encrypt(&recipient, self.data.to_string().as_bytes()).map_err(err)?;
        if encrypted.len() > 1024 * 1024 {
            return Err("Drive vault too large".into());
        }
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(err)?;
        tmp.write_all(&encrypted).map_err(err)?;
        tmp.as_file().sync_all().map_err(err)?;
        let lock = std::fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("google-drive.lock"))
            .map_err(err)?;
        lock.lock().map_err(err)?;
        let current = match std::fs::read(&path) {
            Ok(b) => Some(crate::media::digest(&b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(err(e)),
        };
        if current != self.fingerprint {
            return Err("Drive accounts changed in another window. Unlock again.".into());
        }
        tmp.persist(path).map_err(err)?;
        self.fingerprint = Some(crate::media::digest(&encrypted));
        Ok(())
    }
    pub fn accounts(&self) -> Vec<Account> {
        self.data["accounts"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(id, v)| Account {
                id: id.clone(),
                email: v["email"].as_str().unwrap_or(id).to_owned(),
                credentials: v.clone(),
                access: Default::default(),
            })
            .collect()
    }
    pub fn configured(&self) -> bool {
        self.data["client"].is_object()
    }
    pub fn forget(mut self, id: &str) -> Result<Self> {
        self.data["accounts"]
            .as_object_mut()
            .ok_or("Missing accounts")?
            .remove(id);
        self.save()?;
        Ok(self)
    }
    pub fn login(
        mut self,
        config: String,
        cancel: Arc<AtomicBool>,
        launch: impl FnOnce(String),
    ) -> Result<Self> {
        let client = if config.trim().is_empty() {
            self.data["client"].clone()
        } else {
            let v: Value =
                serde_json::from_str(&config).map_err(|_| "Invalid Google OAuth client JSON")?;
            let c = if v["installed"].is_object() {
                &v["installed"]
            } else {
                &v["web"]
            };
            json!({"client_id":field(c,"client_id")?,"client_secret":field(c,"client_secret")?})
        };
        let id = field(&client, "client_id")?;
        if !id.ends_with(".apps.googleusercontent.com") {
            return Err("Invalid Google client ID".into());
        }
        let listener = TcpListener::bind("127.0.0.1:43782").map_err(err)?;
        listener.set_nonblocking(true).map_err(err)?;
        let state = random()?;
        let verifier = random()?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let query = form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("client_id", id),
                ("redirect_uri", REDIRECT),
                ("response_type", "code"),
                ("scope", "https://www.googleapis.com/auth/drive"),
                ("state", &state),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
                ("access_type", "offline"),
                ("prompt", "consent select_account"),
            ])
            .finish();
        launch(format!(
            "https://accounts.google.com/o/oauth2/v2/auth?{query}"
        ));
        let start = Instant::now();
        let code = loop {
            if cancel.load(Ordering::Relaxed) || start.elapsed() > Duration::from_secs(300) {
                return Err("Sign-in cancelled or expired".into());
            }
            let (mut socket, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                Err(e) => return Err(err(e)),
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .map_err(err)?;
            let mut line = String::new();
            if BufReader::new((&socket).take(16384))
                .read_line(&mut line)
                .is_err()
            {
                continue;
            }
            let Some(result) = callback(&line, &state) else {
                continue;
            };
            let _=socket.write_all(b"HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nReturn to BigThoughts.");
            break result?;
        };
        drop(listener);
        let token = exchange(
            &client,
            &[
                ("code", &code),
                ("code_verifier", &verifier),
                ("redirect_uri", REDIRECT),
                ("grant_type", "authorization_code"),
            ],
        )?;
        let user = get_json(
            "https://www.googleapis.com/drive/v3/about?fields=user",
            field(&token, "access_token")?,
        )?;
        let user = &user["user"];
        let key = field(user, "permissionId")?;
        self.data["accounts"][key] = json!({"client":client,"email":field(user,"emailAddress")?,"refresh_token":field(&token,"refresh_token")?});
        self.data["client"] = client;
        self.save()?;
        Ok(self)
    }
}
fn callback(line: &str, state: &str) -> Option<Result<String>> {
    let query = line.strip_prefix("GET /?")?.split_once(" HTTP/1.")?.0;
    let args: std::collections::HashMap<_, _> = form_urlencoded::parse(query.as_bytes()).collect();
    if args.get("state")? != state {
        return None;
    }
    Some(
        args.get("code")
            .filter(|v| !v.is_empty())
            .map(|s| s.to_string())
            .ok_or_else(|| "Google authorization declined".into()),
    )
}
fn exchange(client: &Value, params: &[(&str, &str)]) -> Result<Value> {
    let mut fields = params.to_vec();
    fields.push(("client_id", field(client, "client_id")?));
    fields.push(("client_secret", field(client, "client_secret")?));
    let response = agent()
        .post("https://oauth2.googleapis.com/token")
        .send_form(fields)
        .map_err(|_| "Google authorization failed. Check credentials or sign in again.")?;
    json_response(response)
}
#[derive(Clone)]
pub struct Account {
    pub id: String,
    pub email: String,
    credentials: Value,
    access: Arc<Mutex<Option<(String, Instant)>>>,
}
impl Account {
    pub(super) fn token(&self) -> Result<String> {
        let mut cached = self.access.lock().map_err(|_| "Drive token unavailable")?;
        if let Some((token, until)) = &*cached
            && *until > Instant::now()
        {
            return Ok(token.clone());
        }
        let v = exchange(
            &self.credentials["client"],
            &[
                ("refresh_token", field(&self.credentials, "refresh_token")?),
                ("grant_type", "refresh_token"),
            ],
        )?;
        let token = field(&v, "access_token")?.to_owned();
        *cached = Some((
            token.clone(),
            Instant::now()
                + Duration::from_secs(
                    v["expires_in"]
                        .as_u64()
                        .unwrap_or(300)
                        .min(3600)
                        .saturating_sub(90),
                ),
        ));
        Ok(token)
    }
}
#[test]
fn callback_requires_state_and_decodes_code() {
    assert!(callback("GET /?code=a&state=x HTTP/1.1", "y").is_none());
    assert_eq!(
        callback("GET /?state=x&code=a%2Fb HTTP/1.1", "x")
            .unwrap()
            .unwrap(),
        "a/b"
    );
}
