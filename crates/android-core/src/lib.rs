#[cfg(target_os = "android")]
mod android {
    use jni::{
        objects::{JClass, JString},
        sys::jstring,
        JNIEnv,
    };
    use std::{ptr::null_mut, sync::OnceLock};
    use tokio::runtime::{Builder, Runtime};

    #[no_mangle]
    pub extern "system" fn Java_com_rmusic_core_NativeCoreGateway_verifyRoutes(
        mut env: JNIEnv<'_>,
        _: JClass<'_>,
        raw: JString<'_>,
        identity: JString<'_>,
        key: JString<'_>,
    ) -> jstring {
        let (Ok(raw), Ok(identity), Ok(key)) = (
            env.get_string(&raw).map(String::from),
            env.get_string(&identity).map(String::from),
            env.get_string(&key).map(String::from),
        ) else {
            return null_mut();
        };
        rmusic_remote::runtime::Manifest::mobile_routes(&raw, &identity, &key)
            .ok()
            .and_then(|value| env.new_string(value).ok())
            .map(JString::into_raw)
            .unwrap_or(null_mut())
    }

    #[no_mangle]
    pub extern "system" fn Java_com_rmusic_core_NativeCoreGateway_open(
        mut env: JNIEnv<'_>,
        _: JClass<'_>,
        address: JString<'_>,
        identity: JString<'_>,
        key: JString<'_>,
    ) -> jstring {
        static RUNTIME: OnceLock<Result<Runtime, std::io::Error>> = OnceLock::new();
        let (Ok(address), Ok(identity), Ok(key)) = (
            env.get_string(&address).map(String::from),
            env.get_string(&identity).map(String::from),
            env.get_string(&key).map(String::from),
        ) else {
            return null_mut();
        };
        let runtime = RUNTIME.get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
        });
        let gateway = runtime.as_ref().ok().and_then(|runtime| {
            runtime
                .block_on(rmusic_remote::native::open_core(
                    &address,
                    identity,
                    key,
                    None,
                    address.starts_with("https://"),
                ))
                .ok()
        });
        match gateway {
            Some(gateway) => env
                .new_string(&gateway.address)
                .map(JString::into_raw)
                .unwrap_or(null_mut()),
            None => null_mut(),
        }
    }
}
