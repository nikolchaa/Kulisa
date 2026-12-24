//! Motion sensors across platforms: the NDK on Android, CoreMotion on iOS and DeviceMotion
//! events in browsers. Desktops have none.

use std::time::Duration;

use kulisa_platform::Motion;
use web_time::Instant;

/// How often to ask how the screen is turned: it costs more than a reading, and the system
/// takes longer than this to turn it.
const ASK_TURNS: Duration = Duration::from_millis(200);

/// Whether this platform can read motion sensors at all (`touch`: a browser on a touch screen).
pub fn available(_touch: bool) -> bool {
    cfg!(any(target_os = "android", target_os = "ios")) || (cfg!(target_arch = "wasm32") && _touch)
}

pub struct Sensors {
    #[cfg(target_os = "android")]
    android: Option<crate::android_sensors::Sensors>,
    #[cfg(target_os = "ios")]
    ios: Option<crate::ios::MotionSensors>,
    on: bool,
    /// How the screen is turned, in quarter turns, and when that was asked.
    turns: (u8, Option<Instant>),
}

/// How the system has turned the screen, where the sensors do not turn with it.
fn screen_turns() -> Option<u8> {
    #[cfg(target_os = "android")]
    return crate::android::screen_turns();
    #[cfg(target_os = "ios")]
    return crate::ios::screen_turns();
    #[cfg(target_arch = "wasm32")]
    return Some(kulisa_platform::web_screen_turns());
    #[allow(unreachable_code)]
    None
}

impl Sensors {
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "android")]
            android: None,
            #[cfg(target_os = "ios")]
            ios: None,
            on: false,
            turns: (0, None),
        }
    }

    pub fn set(&mut self, on: bool) {
        self.on = on;
        #[cfg(target_os = "android")]
        {
            if on && self.android.is_none() {
                self.android = crate::android_sensors::Sensors::new();
                if self.android.is_none() {
                    log::warn!("motion sensors: none available");
                }
            }
            if let Some(s) = &mut self.android {
                s.set(on);
            }
        }
        #[cfg(target_os = "ios")]
        {
            if on && self.ios.is_none() {
                self.ios = Some(crate::ios::MotionSensors::new());
            }
            if let Some(s) = &mut self.ios {
                s.set(on);
            }
        }
        #[cfg(target_arch = "wasm32")]
        if on {
            kulisa_platform::web_motion_start();
        } else {
            kulisa_platform::web_motion_stop();
        }
    }

    /// The latest reading in the screen's frame, while the sensors are on.
    pub fn poll(&mut self) -> Option<Motion> {
        let motion = self.on.then(|| self.read())??;
        if self.turns.1.is_none_or(|asked| asked.elapsed() > ASK_TURNS) {
            self.turns = (screen_turns().unwrap_or(self.turns.0), Some(Instant::now()));
        }
        Some(motion.turned(self.turns.0))
    }

    fn read(&mut self) -> Option<Motion> {
        #[cfg(target_os = "android")]
        return self.android.as_mut().and_then(|s| s.poll());
        #[cfg(target_os = "ios")]
        return self.ios.as_mut().and_then(|s| s.poll());
        #[cfg(target_arch = "wasm32")]
        return kulisa_platform::web_motion();
        #[allow(unreachable_code)]
        None
    }
}
