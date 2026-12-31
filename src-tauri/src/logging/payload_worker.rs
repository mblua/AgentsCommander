use std::sync::OnceLock;

static PAYLOAD_PANIC_HOOK: OnceLock<()> = OnceLock::new();

thread_local! {
    static PAYLOAD_WORKER_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub(crate) struct PayloadWorkerGuard;

impl PayloadWorkerGuard {
    pub(crate) fn enter() -> Self {
        PAYLOAD_PANIC_HOOK.get_or_init(|| {
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |information| {
                let suppressed = PAYLOAD_WORKER_DEPTH.with(|depth| depth.get() > 0);
                if !suppressed {
                    previous(information);
                }
            }));
        });
        PAYLOAD_WORKER_DEPTH.with(|depth| depth.set(depth.get().saturating_add(1)));
        Self
    }
}

impl Drop for PayloadWorkerGuard {
    fn drop(&mut self) {
        PAYLOAD_WORKER_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}
