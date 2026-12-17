//! Linux receiver. Configuration stays in the user profile. The public service
//! only sees signalling and the browser receives no desktop credentials.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env,
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{Mutex, Notify};
use webrtc::{
    api::{setting_engine::SettingEngine, APIBuilder},
    data_channel::{data_channel_message::DataChannelMessage, RTCDataChannel},
    ice::network_type::NetworkType,
    peer_connection::peer_connection_state::RTCPeerConnectionState,
};
#[derive(Serialize, Deserialize)]
struct Config {
    server: String,
    folder: PathBuf,
    interface: String,
    phone: String,
    laptop: String,
}
fn ask(question: &str, default: &str) -> Result<String> {
    print!("{question} [{default}]: ");
    io::stdout().flush()?;
    let mut s = String::new();
    ensure!(io::stdin().read_line(&mut s)? > 0);
    Ok(if s.trim().is_empty() {
        default.to_owned()
    } else {
        s.trim().to_owned()
    })
}
fn key() -> String {
    format!("{:032x}", rand::random::<u128>())
}
fn configure(path: &PathBuf, old: Option<Config>) -> Result<()> {
    let docs = Command::new("xdg-user-dir")
        .arg("DOCUMENTS")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or(format!("{}/Documents", env::var("HOME")?));
    let mut c = old.unwrap_or(Config {
        server: String::new(),
        folder: PathBuf::from(docs).join("Snapath"),
        interface: String::new(),
        phone: key(),
        laptop: key(),
    });
    c.server = ask("HTTPS URL", &c.server)?.trim_end_matches('/').into();
    ensure!(c.server.starts_with("https://"));
    c.folder = ask("Папка", c.folder.to_str().context("UTF-8")?)?.into();
    ensure!(c.folder.is_absolute());
    fs::create_dir_all(&c.folder)?;
    c.interface = ask(
        "Интерфейс (auto = Wi-Fi/Ethernet)",
        if c.interface.is_empty() {
            "auto"
        } else {
            &c.interface
        },
    )?;
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension("tmp");
    File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?
        .write_all(&serde_json::to_vec_pretty(&c)?)?;
    fs::rename(tmp, path)?;
    Ok(())
}
/// Keep paths pasteable and strip terminal control characters and shell syntax.
fn safe(name: &str) -> String {
    let s: String = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .chars()
        .map(|x| {
            if x.is_alphanumeric() || "._-".contains(x) {
                x
            } else {
                '_'
            }
        })
        .take(55)
        .collect();
    if s.is_empty() {
        "file".into()
    } else {
        s
    }
}
fn clipboard(text: &str) -> Result<()> {
    let mut p = Command::new("wl-copy").stdin(Stdio::piped()).spawn()?;
    p.stdin.take().unwrap().write_all(text.as_bytes())?;
    ensure!(p.wait()?.success());
    Ok(())
}
/// Stage until the sender finishes. A dropped connection removes its staging tree.
#[derive(Default)]
struct Batch {
    dir: PathBuf,
    files: Vec<String>,
    current: Option<File>,
    left: u64,
    total: u64,
    done: bool,
}
impl Drop for Batch {
    fn drop(&mut self) {
        if !self.dir.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}
impl Batch {
    /// Link completed files into the shared inbox without replacing earlier
    /// uploads. Keep staging links until all names are reserved so an error
    /// can roll back this batch without touching pre-existing files.
    fn publish(&mut self, root: &std::path::Path) -> Result<String> {
        let mut published = Vec::new();
        for name in &self.files {
            let source = self.dir.join(name);
            let mut dest = root.join(name);
            loop {
                match fs::hard_link(&source, &dest) {
                    Ok(()) => {
                        published.push(dest);
                        break;
                    }
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                        dest = root.join(format!("{}-{name}", &key()[..12]));
                    }
                    Err(e) => {
                        for path in published {
                            let _ = fs::remove_file(path);
                        }
                        return Err(e.into());
                    }
                }
            }
        }
        self.done = true;
        if fs::remove_dir_all(&self.dir).is_ok() {
            self.dir.clear();
        }
        Ok(published
            .iter()
            .map(|path| {
                let p = path.to_string_lossy().to_string();
                if p.chars().all(|c| c.is_alphanumeric() || "/._-".contains(c)) {
                    p
                } else {
                    format!("'{}'", p.replace('\'', "'\"'\"'"))
                }
            })
            .collect::<Vec<_>>()
            .join(" "))
    }

    fn receive(
        &mut self,
        root: &std::path::Path,
        m: DataChannelMessage,
    ) -> Result<Option<&'static str>> {
        ensure!(!self.done);
        if !m.is_string {
            ensure!(m.data.len() as u64 <= self.left);
            self.current
                .as_mut()
                .context("header")?
                .write_all(&m.data)?;
            self.left -= m.data.len() as u64;
            return Ok(None);
        }
        ensure!(self.left == 0);
        if let Some(mut f) = self.current.take() {
            f.flush()?
        }
        let v: Value = serde_json::from_slice(&m.data)?;
        if v["end"] == true {
            ensure!(!self.files.is_empty());
            let paths = self.publish(root)?;
            return Ok(Some(if clipboard(&paths).is_ok() {
                "ok"
            } else {
                "saved"
            }));
        }
        ensure!(self.files.len() < 100);
        self.left = v["size"].as_u64().context("size")?;
        self.total = self.total.checked_add(self.left).context("overflow")?;
        ensure!(self.total <= 2 * 1024 * 1024 * 1024);
        if self.files.is_empty() {
            let d = root.join(format!(".part-{}", key()));
            fs::create_dir(&d)?;
            self.dir = d;
        }
        let name = format!(
            "{:03}-{}",
            self.files.len() + 1,
            safe(v["name"].as_str().context("name")?)
        );
        self.current = Some(
            File::options()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(self.dir.join(&name))?,
        );
        self.files.push(name);
        Ok(None)
    }
}
async fn post(http: &reqwest::Client, c: &Config, route: &str, data: Value) -> Result<Value> {
    Ok(http
        .post(format!("{}/{}", c.server, route))
        .bearer_auth(&c.laptop)
        .json(&data)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}
/// ICE lite waits for the phone's authenticated connectivity check. No STUN,
/// TURN or docker bridge candidates. Re-enumerate interfaces on every offer.
async fn handle(http: &reqwest::Client, c: &Config, job: Value) -> Result<()> {
    let mut se = SettingEngine::default();
    let iface = c.interface.clone();
    se.set_lite(true);
    se.set_network_types(vec![NetworkType::Udp4]);
    se.set_ip_filter(Box::new(
        |ip| matches!(ip,std::net::IpAddr::V4(v) if v.is_private()),
    ));
    se.set_interface_filter(Box::new(move |n| {
        if iface == "auto" {
            n.starts_with("wl") || n.starts_with("en") || n.starts_with("eth")
        } else {
            n == iface
        }
    }));
    let pc = APIBuilder::new()
        .with_setting_engine(se)
        .build()
        .new_peer_connection(Default::default())
        .await?;
    let stop = Arc::new(Notify::new());
    let notify = stop.clone();
    pc.on_peer_connection_state_change(Box::new(move |state| {
        if matches!(
            state,
            RTCPeerConnectionState::Failed
                | RTCPeerConnectionState::Disconnected
                | RTCPeerConnectionState::Closed
        ) {
            notify.notify_one()
        }
        Box::pin(async {})
    }));
    let root = c.folder.clone();
    let batch = Arc::new(Mutex::new(Batch::default()));
    let opened = Arc::new(Notify::new());
    let started = opened.clone();
    let finished = stop.clone();
    pc.on_data_channel(Box::new(move |dc: Arc<RTCDataChannel>| {
        started.notify_one();
        let finish = finished.clone();
        dc.on_close(Box::new(move || {
            finish.notify_one();
            Box::pin(async {})
        }));
        let weak = Arc::downgrade(&dc);
        let root = root.clone();
        let batch = batch.clone();
        Box::pin(async move {
            dc.on_message(Box::new(move |m| {
                let root = root.clone();
                let weak = weak.clone();
                let batch = batch.clone();
                Box::pin(async move {
                    let mut b = batch.lock().await;
                    let result = b.receive(&root, m).unwrap_or_else(|_| {
                        b.done = true;
                        Some("error")
                    });
                    if let (Some(s), Some(ch)) = (result, weak.upgrade()) {
                        let _ = ch.send_text(s).await;
                    }
                })
            }));
        })
    }));
    let result: Result<()> = async {
        pc.set_remote_description(serde_json::from_value(job["offer"].clone())?)
            .await?;
        let answer = pc.create_answer(None).await?;
        let mut gathered = pc.gathering_complete_promise().await;
        pc.set_local_description(answer).await?;
        gathered.recv().await;
        post(
            http,
            c,
            "answer",
            json!({"id":job["id"],"answer":pc.local_description().await}),
        )
        .await?;
        // A phone on isolated Wi-Fi must not monopolize the next attempt.
        tokio::select! {
            _ = stop.notified() => (),
            _ = tokio::time::sleep(Duration::from_secs(20)) => (),
            _ = opened.notified() => {
                let _ = tokio::time::timeout(Duration::from_secs(1800), stop.notified()).await;
            }
        }
        Ok(())
    }
    .await;
    pc.close().await?;
    result
}
// One active transfer needs no per-core pool on a many-core laptop.
#[tokio::main(worker_threads = 2)]
async fn main() -> Result<()> {
    let path = PathBuf::from(env::var("HOME")?).join(".config/snapath/config.json");
    let cfg = if path.exists() {
        Some(serde_json::from_slice::<Config>(&fs::read(&path)?)?)
    } else {
        None
    };
    let cmd = env::args().nth(1).unwrap_or_else(|| "setup".into());
    if cmd == "setup" {
        return configure(&path, cfg);
    }
    let c = cfg.context("Run snapath setup")?;
    match cmd.as_str() {
        "pair" => {
            use qrcode::{render::unicode::Dense1x2, QrCode};
            let qr = QrCode::new(format!("{}/#{}", c.server, c.phone))?;
            println!(
                "{}\nКлюч для ввода вручную: {}",
                qr.render::<Dense1x2>()
                    .dark_color(Dense1x2::Light)
                    .light_color(Dense1x2::Dark)
                    .build(),
                c.phone
            );
            return Ok(());
        }
        "server-env" => {
            ensure!(
                !std::io::IsTerminal::is_terminal(&io::stdout()),
                "Redirect to a protected file"
            );
            println!("LAPTOP={}\nPHONE={}", c.laptop, c.phone);
            return Ok(());
        }
        "listen" => (),
        _ => anyhow::bail!("setup | pair | listen | server-env"),
    }
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(35))
        .build()?;
    loop {
        match post(&http, &c, "poll", Value::Null).await {
            Ok(job) if job.is_null() => continue,
            Ok(job) => {
                if handle(&http, &c, job).await.is_ok() {
                    continue;
                }
            }
            Err(_) => (),
        }
        eprintln!("Connection interrupted, retrying");
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Untrusted camera names must not introduce path separators or terminal commands.
    #[test]
    fn sanitize() {
        assert_eq!(safe("../dir/IMG 1;\n$.jpg"), "IMG_1___.jpg");
        assert_eq!(safe("фото.png"), "фото.png");
    }
    // A repeat camera name must preserve the older photo and copy only
    // newly published paths in selection order, directly under the inbox.
    #[test]
    fn flat_inbox() -> Result<()> {
        let root = env::temp_dir().join(key());
        let dir = root.join(".part-test");
        fs::create_dir_all(&dir)?;
        fs::write(root.join("001-image.jpg"), "old")?;
        fs::write(dir.join("001-image.jpg"), "first")?;
        fs::write(dir.join("002-image.jpg"), "second")?;
        let mut batch = Batch {
            dir,
            files: vec!["001-image.jpg".into(), "002-image.jpg".into()],
            current: None,
            left: 0,
            total: 0,
            done: false,
        };
        let paths = batch.publish(&root)?;
        let paths: Vec<_> = paths.split(' ').map(std::path::Path::new).collect();
        assert_eq!(paths.len(), 2);
        assert!(paths.iter().all(|p| p.parent() == Some(root.as_path())));
        assert_eq!(fs::read_to_string(paths[0])?, "first");
        assert_eq!(fs::read_to_string(paths[1])?, "second");
        assert_eq!(fs::read_to_string(root.join("001-image.jpg"))?, "old");
        assert_eq!(fs::read_dir(&root)?.count(), 3);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    // A disconnect following an incomplete file must leave no visible batch.
    #[test]
    fn interrupted() -> Result<()> {
        let root = env::temp_dir().join(key());
        fs::create_dir(&root)?;
        {
            let mut batch = Batch::default();
            let msg = |v: Value| DataChannelMessage {
                is_string: true,
                data: v.to_string().into(),
            };
            batch.receive(&root, msg(json!({"name":"a","size":12})))?;
            assert!(batch.receive(&root, msg(json!({"end":true}))).is_err());
        }
        assert_eq!(fs::read_dir(&root)?.count(), 0);
        fs::remove_dir(root)?;
        Ok(())
    }
}
