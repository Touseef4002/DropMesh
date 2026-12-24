use std::{
    fs::File,
    net::SocketAddr,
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

static ACTIVE: Mutex<Option<Handle<SocketAddr>>> = Mutex::new(None);

struct Android {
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
        }
    }

    fn approve(&self, prompt: &str) -> bool {
        self.event("approve", prompt).unwrap_or(false)
    }

    fn saved(&self, _: &Path) {
        let _ = self.event("saved", "");
    }
}

fn stop() {
    if let Some(handle) = ACTIVE.lock().unwrap().as_ref() {
        handle.shutdown();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_dropmesh_HostActivity_stopHost(_: JNIEnv, _: JObject) {
    stop();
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
    let run = || -> Result<(), Box<dyn std::error::Error>> {
        let ui = Android {
            vm: env.get_java_vm()?,
            activity: env.new_global_ref(&activity)?,
        };
        let address: String = env.get_string(&address)?.into();
        let directory = PathBuf::from(String::from(env.get_string(&directory)?));
        let name = env.get_string(&name)?.into();
        let cert = env.convert_byte_array(cert)?;
        let key = env.convert_byte_array(key)?;
        // Java holds its ParcelFileDescriptor open for this entire call.
        let fd = env.call_method(&descriptor, "getFd", "()I", &[])?.i()?;
        let source = unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned()?;
        let offer = Offer::from_reader(File::from(source), name, &directory)?;
        env.call_method(
            &activity,
            "verifySource",
            "(Landroid/os/ParcelFileDescriptor;J)V",
            &[
                JValue::Object(&descriptor),
                JValue::Long(offer.manifest.size as i64),
            ],
        )?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let tls = runtime.block_on(RustlsConfig::from_der(vec![cert], key))?;
        let address = address.parse()?;
        let handle = Handle::new();
        {
            let mut slot = ACTIVE.lock().unwrap();
            if slot.is_some() {
                return Err("A session is already running".into());
            }
            *slot = Some(handle.clone());
        }
        let result = runtime.block_on(serve(
            address,
            tls,
            offer,
            directory.join("received.bin"),
            handle,
            ui,
        ));
        ACTIVE.lock().unwrap().take();
        Ok(result?)
    };
    if let Err(error) = run()
        && !env.exception_check().unwrap_or(true)
    {
        let _ = env.throw_new("java/io/IOException", error.to_string());
    }
}
