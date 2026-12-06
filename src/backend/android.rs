//! Android glue: the app handle, storage folders and the microphone permission.

use android_activity::AndroidApp;
use super::mixer::{Converter, SharedSource, RATE};
use jni::objects::{JClass, JObject, JShortArray, JValue};
use jni::sys::{jboolean, jint};
use jni::{JNIEnv, JavaVM};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static APP: OnceLock<AndroidApp> = OnceLock::new();

const MIC: &str = "android.permission.RECORD_AUDIO";
const STORAGE: &str = "android.permission.WRITE_EXTERNAL_STORAGE";

/// Where recordings are saved when storage access has been granted.
pub const PUBLIC_DOWNLOADS: &str = "/storage/emulated/0/Download";

/// Set once the storage permission has been asked for in this run.
static STORAGE_ASKED: AtomicBool = AtomicBool::new(false);

/// Called once from `android_main`.
pub fn init(app: AndroidApp) {
    let _ = APP.set(app);
}

/// Private to the app. Settings live here.
pub fn files_dir() -> PathBuf {
    APP.get()
        .and_then(|a| a.internal_data_path())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// App-specific external storage (`Android/data/<package>/files`), which needs
/// no storage permission. Falls back to private storage.
pub fn recordings_dir() -> PathBuf {
    APP.get()
        .and_then(|a| a.external_data_path())
        .unwrap_or_else(files_dir)
        .join("Recordings")
}

/// Run `f` with a JNI environment and the Activity object. A pending Java
/// exception is cleared, so one failed call cannot break the next.
fn with_activity<R>(
    f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<R>,
) -> Option<R> {
    let app = APP.get()?;
    let vm_ptr = app.vm_as_ptr();
    let activity_ptr = app.activity_as_ptr();
    if vm_ptr.is_null() || activity_ptr.is_null() {
        return None;
    }
    // SAFETY: Non-null pointers come from `AndroidApp` while the app runs.
    // `JObject::from_raw` does not take ownership or free the Activity.
    let vm = unsafe { JavaVM::from_raw(vm_ptr.cast()) }.ok()?;
    let activity = unsafe { JObject::from_raw(activity_ptr.cast()) };
    let mut env = vm.attach_current_thread().ok()?;
    match f(&mut env, &activity) {
        Ok(v) => Some(v),
        Err(_) => {
            let _ = env.exception_clear();
            None
        }
    }
}


fn permission_granted(name: &str) -> bool {
    let granted = with_activity(|env, activity| {
        let name = JObject::from(env.new_string(name)?);
        env.call_method(
            activity,
            "checkSelfPermission",
            "(Ljava/lang/String;)I",
            &[JValue::Object(&name)],
        )?
        .i()
    });
    granted == Some(0) // PackageManager.PERMISSION_GRANTED
}

/// Shows the system permission dialog. The answer is not reported back; callers
/// check the permission again on the next attempt.
fn request_permission(name: &str, code: i32) {
    let _ = with_activity(|env, activity| {
        let name = JObject::from(env.new_string(name)?);
        let array = env.new_object_array(1, "java/lang/String", JObject::null())?;
        env.set_object_array_element(&array, 0, &name)?;
        let array = JObject::from(array);
        env.call_method(
            activity,
            "requestPermissions",
            "([Ljava/lang/String;I)V",
            &[JValue::Object(&array), JValue::Int(code)],
        )?;
        Ok(())
    });
}

pub fn mic_permission_granted() -> bool {
    permission_granted(MIC)
}

pub fn request_mic_permission() {
    request_permission(MIC, 1);
}

/// Android version number (API level), or 0 if it cannot be read.
pub fn sdk_int() -> i32 {
    with_activity(|env, _| {
        env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()
    })
    .unwrap_or(0)
}

/// Height of the status bar in pixels, which the app's window draws under
/// (NativeActivity gives no safe-area insets). None if it cannot be read.
pub fn status_bar_height_px() -> Option<i32> {
    let px = with_activity(|env, activity| {
        let resources = env
            .call_method(
                activity,
                "getResources",
                "()Landroid/content/res/Resources;",
                &[],
            )?
            .l()?;
        let name = JObject::from(env.new_string("status_bar_height")?);
        let kind = JObject::from(env.new_string("dimen")?);
        let package = JObject::from(env.new_string("android")?);
        let id = env
            .call_method(
                &resources,
                "getIdentifier",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
                &[
                    JValue::Object(&name),
                    JValue::Object(&kind),
                    JValue::Object(&package),
                ],
            )?
            .i()?;
        if id == 0 {
            return Ok(0);
        }
        env.call_method(&resources, "getDimensionPixelSize", "(I)I", &[JValue::Int(id)])?
            .i()
    })?;
    (px > 0).then_some(px)
}

/// Android 11+ has no plain storage permission for the Downloads folder: the
/// person must switch on "All files access" for the app in Settings.
pub fn storage_granted() -> bool {
    if sdk_int() >= 30 {
        with_activity(|env, _| {
            env.call_static_method(
                "android/os/Environment",
                "isExternalStorageManager",
                "()Z",
                &[],
            )?
            .z()
        })
        .unwrap_or(false)
    } else {
        permission_granted(STORAGE)
    }
}

fn request_storage() {
    if sdk_int() < 30 {
        request_permission(STORAGE, 2);
        return;
    }
    let _ = with_activity(|env, activity| {
        let pkg = env
            .call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])?
            .l()?;
        let pkg: String = env.get_string(&jni::objects::JString::from(pkg))?.into();
        let uri_text = JObject::from(env.new_string(format!("package:{pkg}"))?);
        let uri = env
            .call_static_method(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(&uri_text)],
            )?
            .l()?;
        let action = JObject::from(
            env.new_string("android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION")?,
        );
        let intent = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;Landroid/net/Uri;)V",
            &[JValue::Object(&action), JValue::Object(&uri)],
        )?;
        env.call_method(
            activity,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )?;
        Ok(())
    });
}

/// The folder to save into. With storage access it is the public Downloads
/// folder. Without it, the first call asks for access and fails; later calls
/// fall back to the app's own folder so recording is never blocked.
pub fn output_dir() -> Result<PathBuf, String> {
    if storage_granted() {
        return Ok(PathBuf::from(PUBLIC_DOWNLOADS));
    }
    if !STORAGE_ASKED.swap(true, Ordering::SeqCst) {
        request_storage();
        return Err("Allow storage access to save to Downloads, then try again. \
                    (Trying again without it saves to the app's folder.)"
            .into());
    }
    Ok(recordings_dir())
}

// ------------------------------------------------- other apps' audio (Android 10+)
//
// The Java side (android/java) shows the screen-capture dialog, runs a
// foreground service and calls `nativePush` with what it captured.

/// True while the Java capture service is running.
static CAPTURE_RUNNING: AtomicBool = AtomicBool::new(false);

struct Sink {
    buffer: SharedSource,
    converter: Converter,
}

/// Where captured samples go; None when no recording session wants them.
static SINK: Mutex<Option<Sink>> = Mutex::new(None);

pub fn app_audio_running() -> bool {
    CAPTURE_RUNNING.load(Ordering::SeqCst)
}

/// Shows the screen-capture dialog. When the person agrees, the service starts
/// and `app_audio_running` turns true; the answer is not reported back.
pub fn request_app_audio() {
    let _ = with_activity(|env, activity| {
        env.call_method(activity, "requestAppAudioCapture", "()V", &[])?;
        Ok(())
    });
}

/// Route captured samples into `buffer` until `detach_app_audio`.
pub fn attach_app_audio(buffer: SharedSource) {
    if let Ok(mut sink) = SINK.lock() {
        *sink = Some(Sink {
            buffer,
            converter: Converter::new(RATE, 2),
        });
    }
}

/// Stop routing samples and end the capture service. Android asks again the
/// next time, so the screen-capture grant does not outlive the recording.
pub fn detach_app_audio() {
    if let Ok(mut sink) = SINK.lock() {
        *sink = None;
    }
    let _ = with_activity(|env, activity| {
        env.call_method(activity, "stopAppAudioCapture", "()V", &[])?;
        Ok(())
    });
}

/// Called by `CaptureService` with interleaved 16-bit stereo samples.
#[no_mangle]
pub extern "system" fn Java_dev_freeclip_recorder_CaptureService_nativePush(
    mut env: JNIEnv,
    _class: JClass,
    samples: JShortArray,
    count: jint,
) {
    let mut raw = vec![0i16; count.max(0) as usize];
    if env.get_short_array_region(&samples, 0, &mut raw).is_err() {
        let _ = env.exception_clear();
        return;
    }
    let floats: Vec<f32> = raw.iter().map(|&s| s as f32 / 32768.0).collect();
    if let Ok(mut guard) = SINK.lock() {
        if let Some(sink) = guard.as_mut() {
            let converted = sink.converter.convert(&floats);
            if let Ok(mut buffer) = sink.buffer.lock() {
                buffer.push(&converted);
            }
        }
    }
}

/// Called by `CaptureService` when capture starts or stops.
#[no_mangle]
pub extern "system" fn Java_dev_freeclip_recorder_CaptureService_nativeState(
    _env: JNIEnv,
    _class: JClass,
    running: jboolean,
) {
    CAPTURE_RUNNING.store(running != 0, Ordering::SeqCst);
}
