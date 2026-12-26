use std::{
    fs::File,
    os::fd::BorrowedFd,
    path::{Path, PathBuf},
    sync::Mutex,
};

use axum_server::{Handle, tls_rustls::RustlsConfig};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JByteArray, JObject, JString, JValue},
};

use crate::{HostUi, Offer, serve};

static ACTIVE: Mutex<Option<tokio::sync::oneshot::Sender<()>>> = Mutex::new(None);

struct Android {
    fingerprint: String,
    vm: JavaVM,
    activity: GlobalRef,
}

impl Android {
    fn event(&self, kind: &str, detail: &str) -> jni::errors::Result<bool> {
        let mut env = self.vm.attach_current_thread()?;
        env.with_local_frame(4, |env| {
            let kind = env.new_string(kind)?;
            let detail = env.new_string(detail)?;
            env.call_method(
                &self.activity,
                "onHostEvent",
                "(Ljava/lang/String;Ljava/lang/String;)Z",
                &[JValue::Object(&kind), JValue::Object(&detail)],
            )?
            .z()
        })
    }
}

impl HostUi for Android {
    fn ready(&self, origin: &str, invite: &str) {
        if !self
            .event("ready", &format!("{origin}/#{invite}"))
            .unwrap_or(false)
        {
            stop();
        } else {
            let _ = self.event("fingerprint", &self.fingerprint);
        }
    }

    fn pairing(&self, code: &str) {
        let _ = self.event("pairing", code);
    }

    fn connected(&self) {
        let _ = self.event("paired", "");
    }

    fn progress(&self, verified: u64, size: u64) {
        let _ = self.event("progress", &format!("{verified} / {size} bytes verified"));
    }

    fn approve(&self, prompt: &str) -> bool {
        self.event("approve", prompt).unwrap_or(false)
    }

    fn saved(&self, _: &Path) {
        let _ = self.event("saved", "");
    }
}

fn stop() {
    if let Some(handle) = ACTIVE.lock().unwrap().take() {
        let _ = handle.send(());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_dropmesh_HostActivity_stopHost(_: JNIEnv, _: JObject) {
    stop();
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn read_offer(
    env: &mut JNIEnv,
    activity: &JObject,
    descriptor: &JObject,
    name: String,
    directory: &Path,
) -> Result<Offer> {
    // Java holds its ParcelFileDescriptor open for this entire call.
    let fd = env.call_method(descriptor, "getFd", "()I", &[])?.i()?;
    let source = unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned()?;
    let offer = Offer::from_reader(File::from(source), name, directory)?;
    env.call_method(
        activity,
        "verifySource",
        "(Landroid/os/ParcelFileDescriptor;J)V",
        &[
            JValue::Object(descriptor),
            JValue::Long(offer.manifest.size as i64),
        ],
    )?;
    Ok(offer)
}

fn run(session: impl Future<Output = Result<()>>) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    {
        let mut slot = ACTIVE.lock().unwrap();
        if slot.is_some() {
            return Err("A session is already running".into());
        }
        *slot = Some(tx);
    }
    let result = runtime.block_on(async {
        tokio::select! {
            result = session => result,
            _ = rx => Ok(()),
        }
    });
    ACTIVE.lock().unwrap().take();
    result
}

fn report(env: &mut JNIEnv, result: Result<()>) {
    if let Err(error) = result
        && !env.exception_check().unwrap_or(true)
    {
        let _ = env.throw_new("java/io/IOException", error.to_string());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_dropmesh_HostActivity_runHost(
    mut env: JNIEnv,
    activity: JObject,
    address: JString,
    directory: JString,
    name: JString,
    descriptor: JObject,
    cert: JByteArray,
    key: JByteArray,
) {
    let result = (|| {
        let address: String = env.get_string(&address)?.into();
        let directory = PathBuf::from(String::from(env.get_string(&directory)?));
        let name = env.get_string(&name)?.into();
        let cert = env.convert_byte_array(cert)?;
        let key = env.convert_byte_array(key)?;
        let ui = Android {
            vm: env.get_java_vm()?,
            activity: env.new_global_ref(&activity)?,
            fingerprint: crate::fingerprint(&cert),
        };
        let offer = read_offer(&mut env, &activity, &descriptor, name, &directory)?;
        run(async move {
            let tls = RustlsConfig::from_der(vec![cert], key).await?;
            Ok(serve(
                address.parse()?,
                tls,
                offer,
                directory.join("received.bin"),
                Handle::new(),
                ui,
            )
            .await?)
        })
    })();
    report(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_dropmesh_HostActivity_nearby(
    mut env: JNIEnv,
    _: JObject,
    local: JString,
) -> jni::sys::jstring {
    let result = (|| -> Result<_> {
        let local: String = env.get_string(&local)?.into();
        let list = crate::nearby(local.parse()?)?
            .into_iter()
            .map(|ip| ip.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(env.new_string(list)?.into_raw())
    })();
    result.unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_dropmesh_HostActivity_runPeer(
    mut env: JNIEnv,
    activity: JObject,
    address: JString,
    directory: JString,
    invite: JString,
    name: JString,
    descriptor: JObject,
) {
    let result = (|| {
        let address: String = env.get_string(&address)?.into();
        let directory = PathBuf::from(String::from(env.get_string(&directory)?));
        let invite: String = env.get_string(&invite)?.into();
        let ui = Android {
            vm: env.get_java_vm()?,
            activity: env.new_global_ref(&activity)?,
            fingerprint: String::new(),
        };
        let action = if descriptor.is_null() {
            crate::Action::Receive(directory.join("received.bin"))
        } else {
            let name = env.get_string(&name)?.into();
            crate::Action::Send(read_offer(
                &mut env,
                &activity,
                &descriptor,
                name,
                &directory,
            )?)
        };
        run(async move {
            if !ui.event("connecting", "")? {
                return Ok(());
            }
            crate::transfer(address.parse()?, &invite, action, ui).await
        })
    })();
    report(&mut env, result);
}
