// Device endpoints come only from the desktop's local preferences. Never
// forward thread, project or provider content to a device host.
use anyhow::{Context, Result, bail, ensure};
use async_channel::Sender;
use serde_json::Value;
use std::{process::Stdio, time::Duration};
use tokio::{process::Command, sync::mpsc};

#[derive(Clone, PartialEq, Default)]
pub(super) struct Host {
    pub alias: Option<String>,
    pub options: Vec<String>,
}

#[derive(Clone)]
pub(super) struct Device {
    pub id: String,
    pub name: String,
    pub apple: bool,
    pub booted: bool,
}

#[derive(Default)]
pub(super) struct Listing {
    pub devices: Vec<Device>,
    pub ios: bool,
    pub android: bool,
}

pub(super) enum Update {
    List(Listing),
    Frame(image::RgbaImage),
    Error(String),
}

fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 192
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}

impl Host {
    async fn run(&self, exe: &'static str, args: &[&str]) -> Result<Vec<u8>> {
        let mut cmd = if let Some(alias) = &self.alias {
            ensure!(
                alias.split('@').count() <= 2 && alias.split('@').all(safe_id),
                "Invalid SSH target."
            );
            ensure!(
                args.iter().all(|s| *s == "-"
                    || (!s.is_empty()
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._:=-".contains(&b)))),
                "Invalid device argument."
            );
            let mut ssh = Command::new("ssh");
            ssh.args([
                "-T",
                "-oBatchMode=yes",
                "-oConnectTimeout=8",
                "-oClearAllForwardings=yes",
            ])
            .args(&self.options)
            .arg("--")
            .arg(alias)
            .arg(exe);
            ssh
        } else {
            Command::new(exe)
        };
        let result = tokio::time::timeout(
            Duration::from_secs(18),
            cmd.args(args)
                .stdin(Stdio::null())
                .env_remove("G3_READ_TOKEN")
                .env_remove("G3_TOKEN")
                .kill_on_drop(true)
                .output(),
        )
        .await
        .context("Device command timed out")??;
        if !result.status.success() {
            let err = String::from_utf8_lossy(&result.stderr);
            bail!(
                "{exe}: {}",
                err.trim().chars().take(240).collect::<String>()
            );
        }
        Ok(result.stdout)
    }

    pub async fn list(&self) -> Result<Listing> {
        let mut list = Listing::default();
        let (ios, android) = tokio::join!(
            self.run(
                "xcrun",
                &["simctl", "list", "devices", "available", "--json"]
            ),
            self.run("adb", &["devices", "-l"])
        );
        if let Ok(bytes) = &ios {
            let value: Value = serde_json::from_slice(bytes)?;
            if let Some(platforms) = value["devices"].as_object() {
                list.ios = true;
                for (runtime, entries) in platforms {
                    if !runtime.contains(".iOS-") {
                        continue;
                    }
                    for d in entries.as_array().into_iter().flatten() {
                        let Some(id) = d["udid"].as_str().filter(|id| safe_id(id)) else {
                            continue;
                        };
                        list.devices.push(Device {
                            id: id.into(),
                            name: d["name"].as_str().unwrap_or("iOS Simulator").to_owned(),
                            apple: true,
                            booted: d["state"] == "Booted",
                        });
                    }
                }
            }
        }
        if let Ok(bytes) = &android {
            list.android = true;
            for line in String::from_utf8_lossy(bytes).lines() {
                let mut fields = line.split_whitespace();
                let Some(id) = fields.next().filter(|id| safe_id(id)) else {
                    continue;
                };
                if fields.next() != Some("device") {
                    continue;
                }
                let name = fields
                    .find_map(|s| s.strip_prefix("model:"))
                    .unwrap_or(id)
                    .replace('_', " ");
                list.devices.push(Device {
                    id: id.into(),
                    name,
                    apple: false,
                    booted: true,
                });
            }
        }
        if self.alias.is_some() && !list.android && !list.ios {
            anyhow::bail!(
                "Couldn't list devices on this host. {}",
                android.unwrap_err()
            );
        }
        Ok(list)
    }

    pub async fn stream(
        &self,
        device: Device,
        mut input: mpsc::Receiver<(u32, u32)>,
        output: Sender<Update>,
    ) -> Result<()> {
        let id = &device.id;
        if device.apple && !device.booted {
            self.run("xcrun", &["simctl", "boot", id]).await?;
        }
        let mut interval = tokio::time::interval(Duration::from_millis(if self.alias.is_some() {
            700
        } else {
            210
        }));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                tap=input.recv()=>{
                    let Some((x,y))=tap else{return Ok(());};
                    if device.apple {
                        self.run("idb",&["ui","tap",&x.to_string(),&y.to_string(),"--udid",id]).await.context("Install idb on the simulator host for taps.")?;
                    }else{
                        self.run("adb",&["-s",id,"shell","input","tap",&x.to_string(),&y.to_string()]).await?;
                    }
                }
                _=interval.tick()=>{
                    let png=if device.apple {
                        self.run("xcrun",&["simctl","io",id,"screenshot","--type=png","-"]).await?
                    }else{
                        self.run("adb",&["-s",id,"exec-out","screencap","-p"]).await?
                    };
                    ensure!(png.len()<=32*1024*1024,"Device image is too large.");
                    let mut decoder=image::ImageReader::with_format(std::io::Cursor::new(png),image::ImageFormat::Png);
                    let mut limits=image::Limits::default();
                    limits.max_image_width=Some(8192);
                    limits.max_image_height=Some(8192);
                    limits.max_alloc=Some(128*1024*1024);
                    decoder.limits(limits);
                    let mut pixels=decoder.decode()?.into_rgba8();
                    for pixel in pixels.pixels_mut(){pixel.0.swap(0,2);}
                    if output.send(Update::Frame(pixels)).await.is_err(){return Ok(());}
                }
            }
        }
    }
}
