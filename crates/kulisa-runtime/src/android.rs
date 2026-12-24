//! Android activity calls through JNI: orientation lock, system-bar insets, text to speech.

use std::ffi::{CStr, c_void};

use jni_sys::{JNI_OK, JNIEnv, JavaVM, jclass, jint, jmethodID, jobject, jvalue};
use kulisa_lua::Orientation;
use winit::platform::android::activity::AndroidApp;

/// A JNI environment for the current thread. Every call checks for and clears exceptions,
/// so a missing method (older Android) just returns `None`.
struct Env {
    env: *mut JNIEnv,
}

impl Env {
    fn attach(app: &AndroidApp) -> Option<Env> {
        let vm = app.vm_as_ptr() as *mut JavaVM;
        let mut env: *mut JNIEnv = std::ptr::null_mut();
        // SAFETY: android-activity hands out the process's valid JavaVM pointer.
        let ok = unsafe {
            let attach = (**vm).AttachCurrentThread?;
            attach(vm, &mut env as *mut _ as *mut *mut c_void, std::ptr::null_mut())
        };
        (ok == JNI_OK && !env.is_null()).then_some(Env { env })
    }

    /// Clears a pending exception; returns whether there was one.
    fn failed(&self) -> bool {
        // SAFETY: `env` is attached to this thread.
        unsafe {
            let e = &**self.env;
            if (e.ExceptionCheck.unwrap())(self.env) != 0 {
                (e.ExceptionClear.unwrap())(self.env);
                return true;
            }
        }
        false
    }

    fn method(&self, obj: jobject, name: &CStr, sig: &CStr) -> Option<(jclass, jmethodID)> {
        // SAFETY: `obj` is a live reference; the class reference is freed by the caller.
        unsafe {
            let e = &**self.env;
            let class = (e.GetObjectClass?)(self.env, obj);
            let m = (e.GetMethodID?)(self.env, class, name.as_ptr(), sig.as_ptr());
            if self.failed() || m.is_null() {
                (e.DeleteLocalRef?)(self.env, class);
                return None;
            }
            Some((class, m))
        }
    }

    fn drop_ref(&self, r: jobject) {
        if !r.is_null() {
            // SAFETY: `r` is a local reference made on this thread.
            unsafe { ((**self.env).DeleteLocalRef.unwrap())(self.env, r) }
        }
    }

    fn call_object(&self, obj: jobject, name: &CStr, sig: &CStr, args: &[jvalue]) -> Option<jobject> {
        let (class, m) = self.method(obj, name, sig)?;
        // SAFETY: `m` belongs to `obj`'s class and `args` match `sig`.
        let r = unsafe { ((**self.env).CallObjectMethodA?)(self.env, obj, m, args.as_ptr()) };
        self.drop_ref(class);
        (!self.failed() && !r.is_null()).then_some(r)
    }

    fn call_int(&self, obj: jobject, name: &CStr) -> Option<jint> {
        let (class, m) = self.method(obj, name, c"()I")?;
        // SAFETY: as above, for a method taking no arguments.
        let r = unsafe { ((**self.env).CallIntMethodA?)(self.env, obj, m, std::ptr::null()) };
        self.drop_ref(class);
        (!self.failed()).then_some(r)
    }

    fn call_void(&self, obj: jobject, name: &CStr, sig: &CStr, args: &[jvalue]) -> Option<()> {
        let (class, m) = self.method(obj, name, sig)?;
        // SAFETY: as above.
        unsafe { ((**self.env).CallVoidMethodA?)(self.env, obj, m, args.as_ptr()) };
        self.drop_ref(class);
        (!self.failed()).then_some(())
    }

    fn static_int(&self, class: &CStr, name: &CStr) -> Option<jint> {
        // SAFETY: class and method names are valid C strings; references are freed.
        unsafe {
            let e = &**self.env;
            let c = (e.FindClass?)(self.env, class.as_ptr());
            if self.failed() || c.is_null() {
                return None;
            }
            let m = (e.GetStaticMethodID?)(self.env, c, name.as_ptr(), c"()I".as_ptr());
            if self.failed() || m.is_null() {
                self.drop_ref(c);
                return None;
            }
            let r = (e.CallStaticIntMethodA?)(self.env, c, m, std::ptr::null());
            self.drop_ref(c);
            (!self.failed()).then_some(r)
        }
    }

    fn int_field(&self, obj: jobject, name: &CStr) -> Option<jint> {
        // SAFETY: `obj` is live; the field is a public int.
        unsafe {
            let e = &**self.env;
            let class = (e.GetObjectClass?)(self.env, obj);
            let f = (e.GetFieldID?)(self.env, class, name.as_ptr(), c"I".as_ptr());
            self.drop_ref(class);
            if self.failed() || f.is_null() {
                return None;
            }
            let v = (e.GetIntField?)(self.env, obj, f);
            (!self.failed()).then_some(v)
        }
    }
}

/// Locks the activity's orientation (`setRequestedOrientation`).
pub fn set_orientation(app: &AndroidApp, o: Orientation) {
    // ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE / SENSOR_PORTRAIT / FULL_SENSOR.
    let value = match o {
        Orientation::Landscape => 6,
        Orientation::Portrait => 7,
        _ => 10,
    };
    let Some(env) = Env::attach(app) else { return log::warn!("orientation: cannot attach to the JVM") };
    let activity = app.activity_as_ptr() as jobject;
    if env.call_void(activity, c"setRequestedOrientation", c"(I)V", &[jvalue { i: value }]).is_none() {
        log::warn!("orientation: setRequestedOrientation failed");
    }
}

/// The window's system-bar and display-cutout insets in pixels (left, top, right, bottom).
/// Android 15 draws apps edge to edge, under the status and navigation bars.
pub fn insets(app: &AndroidApp) -> Option<[f32; 4]> {
    let env = Env::attach(app)?;
    let activity = app.activity_as_ptr() as jobject;
    let window = env.call_object(activity, c"getWindow", c"()Landroid/view/Window;", &[])?;
    let view = env.call_object(window, c"getDecorView", c"()Landroid/view/View;", &[]);
    env.drop_ref(window);
    let view = view?;
    let root = env.call_object(view, c"getRootWindowInsets", c"()Landroid/view/WindowInsets;", &[]);
    env.drop_ref(view);
    let root = root?;
    // API 30+: insets by type; older: the system window insets.
    let types = env
        .static_int(c"android/view/WindowInsets$Type", c"systemBars")
        .zip(env.static_int(c"android/view/WindowInsets$Type", c"displayCutout"))
        .map(|(a, b)| a | b);
    let result = match types.and_then(|t| {
        env.call_object(root, c"getInsets", c"(I)Landroid/graphics/Insets;", &[jvalue { i: t }])
    }) {
        Some(ins) => {
            let v = [c"left", c"top", c"right", c"bottom"].map(|n| env.int_field(ins, n).unwrap_or(0) as f32);
            env.drop_ref(ins);
            Some(v)
        }
        None => {
            let names = [
                c"getSystemWindowInsetLeft",
                c"getSystemWindowInsetTop",
                c"getSystemWindowInsetRight",
                c"getSystemWindowInsetBottom",
            ];
            Some(names.map(|n| env.call_int(root, n).unwrap_or(0) as f32))
        }
    };
    env.drop_ref(root);
    result
}

/// How the system has turned the screen from its natural orientation, in quarter turns
/// (`Surface.ROTATION_*`).
pub fn screen_turns() -> Option<u8> {
    let app = app()?;
    let env = Env::attach(&app)?;
    let activity = app.activity_as_ptr() as jobject;
    let manager = env.call_object(activity, c"getWindowManager", c"()Landroid/view/WindowManager;", &[])?;
    let display = env.call_object(manager, c"getDefaultDisplay", c"()Landroid/view/Display;", &[]);
    env.drop_ref(manager);
    let display = display?;
    let turns = env.call_int(display, c"getRotation");
    env.drop_ref(display);
    u8::try_from(turns?).ok()
}

impl Env {
    fn new_string(&self, s: &CStr) -> Option<jobject> {
        // SAFETY: `s` is a valid C string; the local reference is freed by the caller.
        let r = unsafe { ((**self.env).NewStringUTF?)(self.env, s.as_ptr()) };
        (!self.failed() && !r.is_null()).then_some(r)
    }

    /// Calls a static method returning an object.
    fn static_object(&self, class: &CStr, name: &CStr, sig: &CStr, args: &[jvalue]) -> Option<jobject> {
        // SAFETY: names are valid C strings, `args` match `sig`, references are freed.
        unsafe {
            let e = &**self.env;
            let c = (e.FindClass?)(self.env, class.as_ptr());
            if self.failed() || c.is_null() {
                return None;
            }
            let m = (e.GetStaticMethodID?)(self.env, c, name.as_ptr(), sig.as_ptr());
            if self.failed() || m.is_null() {
                self.drop_ref(c);
                return None;
            }
            let r = (e.CallStaticObjectMethodA?)(self.env, c, m, args.as_ptr());
            self.drop_ref(c);
            (!self.failed() && !r.is_null()).then_some(r)
        }
    }
}

/// The system's text to speech, kept across frames.
pub struct Tts(jobject);

static APP: std::sync::OnceLock<AndroidApp> = std::sync::OnceLock::new();

/// Remembers the app for what runs outside the event loop's calls.
pub fn set_app(app: &AndroidApp) {
    let _ = APP.set(app.clone());
}

pub fn app() -> Option<AndroidApp> {
    APP.get().cloned()
}

impl Env {
    /// `new class(args)`, as a local reference.
    fn new_object(&self, class: &CStr, sig: &CStr, args: &[jvalue]) -> Option<jobject> {
        // SAFETY: names are valid C strings, `args` match `sig` and references are freed.
        unsafe {
            let e = &**self.env;
            let c = (e.FindClass?)(self.env, class.as_ptr());
            if self.failed() || c.is_null() {
                return None;
            }
            let m = (e.GetMethodID?)(self.env, c, c"<init>".as_ptr(), sig.as_ptr());
            if self.failed() || m.is_null() {
                self.drop_ref(c);
                return None;
            }
            let r = (e.NewObjectA?)(self.env, c, m, args.as_ptr());
            self.drop_ref(c);
            (!self.failed() && !r.is_null()).then_some(r)
        }
    }

    fn call_int_args(&self, obj: jobject, name: &CStr, sig: &CStr, args: &[jvalue]) -> Option<jint> {
        let (class, m) = self.method(obj, name, sig)?;
        // SAFETY: `m` belongs to `obj`'s class and `args` match `sig`.
        let r = unsafe { ((**self.env).CallIntMethodA?)(self.env, obj, m, args.as_ptr()) };
        self.drop_ref(class);
        (!self.failed()).then_some(r)
    }

    fn java_string(&self, s: &str) -> Option<jobject> {
        let c = std::ffi::CString::new(s.replace('\0', " ")).ok()?;
        self.new_string(&c)
    }
}

/// Starts the service; it connects a moment later, and `tts_say` fails until it has.
pub fn tts_create(app: &AndroidApp) -> Option<Tts> {
    let env = Env::attach(app)?;
    let activity = app.activity_as_ptr() as jobject;
    let local = env.new_object(
        c"android/speech/tts/TextToSpeech",
        c"(Landroid/content/Context;Landroid/speech/tts/TextToSpeech$OnInitListener;)V",
        &[jvalue { l: activity }, jvalue { l: std::ptr::null_mut() }],
    )?;
    // SAFETY: `local` is a live local reference; the global one stays for the process.
    let global = unsafe { ((**env.env).NewGlobalRef?)(env.env, local) };
    env.drop_ref(local);
    (!global.is_null()).then_some(Tts(global))
}

/// Speaks; `false` means the service is not ready yet.
pub fn tts_say(
    app: &AndroidApp,
    tts: &Tts,
    text: &str,
    language: &str,
    interrupt: bool,
    volume: f32,
) -> bool {
    let Some(env) = Env::attach(app) else { return false };
    if let Some(tag) = env.java_string(language) {
        let locale = env.static_object(
            c"java/util/Locale",
            c"forLanguageTag",
            c"(Ljava/lang/String;)Ljava/util/Locale;",
            &[jvalue { l: tag }],
        );
        if let Some(locale) = locale {
            env.call_int_args(tts.0, c"setLanguage", c"(Ljava/util/Locale;)I", &[jvalue { l: locale }]);
            env.drop_ref(locale);
        }
        env.drop_ref(tag);
    }
    let Some(bundle) = env.new_object(c"android/os/Bundle", c"()V", &[]) else { return false };
    if let Some(key) = env.new_string(c"volume") {
        env.call_void(
            bundle,
            c"putFloat",
            c"(Ljava/lang/String;F)V",
            &[jvalue { l: key }, jvalue { f: volume }],
        );
        env.drop_ref(key);
    }
    let (Some(chars), Some(id)) = (env.java_string(text), env.new_string(c"kulisa")) else {
        env.drop_ref(bundle);
        return false;
    };
    // QUEUE_FLUSH is 0, QUEUE_ADD is 1. Anything but SUCCESS (0) means not ready.
    let result = env.call_int_args(
        tts.0,
        c"speak",
        c"(Ljava/lang/CharSequence;ILandroid/os/Bundle;Ljava/lang/String;)I",
        &[
            jvalue { l: chars },
            jvalue { i: if interrupt { 0 } else { 1 } },
            jvalue { l: bundle },
            jvalue { l: id },
        ],
    );
    env.drop_ref(id);
    env.drop_ref(chars);
    env.drop_ref(bundle);
    result == Some(0)
}

pub fn tts_stop(app: &AndroidApp, tts: &Tts) {
    if let Some(env) = Env::attach(app) {
        env.call_int(tts.0, c"stop");
    }
}

/// Vibrates the phone for `secs` at `strength` (0..1) through the system `Vibrator`.
pub fn vibrate(app: &AndroidApp, strength: f32, secs: f32) {
    let Some(env) = Env::attach(app) else { return log::warn!("haptics: cannot attach to the JVM") };
    let activity = app.activity_as_ptr() as jobject;
    let ms = ((secs * 1000.0) as i64).max(1);
    let amplitude = ((strength.clamp(0.0, 1.0) * 254.0) as jint + 1).clamp(1, 255);
    let Some(name) = env.new_string(c"vibrator") else { return };
    let service = env.call_object(
        activity,
        c"getSystemService",
        c"(Ljava/lang/String;)Ljava/lang/Object;",
        &[jvalue { l: name }],
    );
    env.drop_ref(name);
    let Some(vibrator) = service else { return log::warn!("haptics: no vibrator service") };
    // VibrationEffect.createOneShot(millis, amplitude), API 26 (our minimum).
    let effect = env.static_object(
        c"android/os/VibrationEffect",
        c"createOneShot",
        c"(JI)Landroid/os/VibrationEffect;",
        &[jvalue { j: ms }, jvalue { i: amplitude }],
    );
    if let Some(effect) = effect {
        let ok =
            env.call_void(vibrator, c"vibrate", c"(Landroid/os/VibrationEffect;)V", &[jvalue { l: effect }]);
        env.drop_ref(effect);
        if ok.is_none() {
            log::warn!("haptics: vibrate failed");
        }
    }
    env.drop_ref(vibrator);
}

/// The soft keyboard's height in pixels (0 when it is hidden), from the root window insets of
/// the IME type (API 30+; older devices report 0 and the system resizes or pans the window).
pub fn keyboard_inset(app: &AndroidApp) -> f32 {
    let get = || -> Option<f32> {
        let env = Env::attach(app)?;
        let activity = app.activity_as_ptr() as jobject;
        let window = env.call_object(activity, c"getWindow", c"()Landroid/view/Window;", &[])?;
        let view = env.call_object(window, c"getDecorView", c"()Landroid/view/View;", &[]);
        env.drop_ref(window);
        let view = view?;
        let root = env.call_object(view, c"getRootWindowInsets", c"()Landroid/view/WindowInsets;", &[]);
        env.drop_ref(view);
        let root = root?;
        let ime = env.static_int(c"android/view/WindowInsets$Type", c"ime");
        let insets = ime.and_then(|t| {
            env.call_object(root, c"getInsets", c"(I)Landroid/graphics/Insets;", &[jvalue { i: t }])
        });
        env.drop_ref(root);
        let insets = insets?;
        let bottom = env.int_field(insets, c"bottom");
        env.drop_ref(insets);
        bottom.map(|b| b as f32)
    };
    get().unwrap_or(0.0)
}
