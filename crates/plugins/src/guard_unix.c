// The crash guard on macOS, Linux and FreeBSD: runs `body(context)` with handlers for the signals
// a fault raises (SIGSEGV, SIGBUS, SIGILL, SIGFPE). A fault on this thread while the body runs
// jumps back here and its signal number comes back instead of ending the process. 0 when the body
// returned normally.
//
// A fault anywhere else (another thread, or this one outside a guarded call) goes on to whatever
// handled the signal before, so the process ends with the system's own crash report as it did
// without the guard, and Rust's stack overflow message still shows.
//
// The jump skips the frames between here and the fault without running what they would clean up.
// Rust allows that only over frames with nothing to clean up, so a guarded closure holds nothing
// that needs dropping while plugin code runs (guard.rs). The copy that crashed is never called
// again and what it holds is kept as the crash left it, so nothing reads the plugin's state.
#include <setjmp.h>
#include <signal.h>
#include <string.h>
#include <pthread.h>

typedef void (*loopcraft_body)(void *context);

static const int SIGNALS[] = {SIGSEGV, SIGBUS, SIGILL, SIGFPE};
#define COUNT (sizeof SIGNALS / sizeof SIGNALS[0])

// What handled each signal before the guard, by its place in SIGNALS.
static struct sigaction previous[COUNT];
static pthread_once_t installed = PTHREAD_ONCE_INIT;

// Where a fault on this thread jumps to: the innermost guarded call running on it, if any.
static __thread sigjmp_buf *volatile landing = NULL;
static __thread volatile sig_atomic_t caught = 0;

static void handler(int sig, siginfo_t *info, void *uc) {
    sigjmp_buf *to = landing;
    if (to != NULL) {
        landing = NULL;
        caught = sig;
        siglongjmp(*to, 1);
    }
    for (unsigned i = 0; i < COUNT; i++) {
        if (SIGNALS[i] != sig) {
            continue;
        }
        const struct sigaction *before = &previous[i];
        if (before->sa_flags & SA_SIGINFO) {
            if (before->sa_sigaction != NULL) {
                before->sa_sigaction(sig, info, uc);
                return;
            }
        } else if (before->sa_handler == SIG_IGN) {
            return;
        } else if (before->sa_handler != SIG_DFL) {
            before->sa_handler(sig);
            return;
        }
        // The system's own action: put it back and raise the signal again. It is held while this
        // handler runs and delivered as it returns, so the process ends by it as it would have
        // without the guard: a fault, and a signal sent with raise() or kill(), which has no
        // instruction to fault again.
        sigaction(sig, before, NULL);
        raise(sig);
        return;
    }
}

static void install(void) {
    for (unsigned i = 0; i < COUNT; i++) {
        struct sigaction ours;
        memset(&ours, 0, sizeof ours);
        ours.sa_sigaction = handler;
        // On the thread's alternate stack where it has one (Rust gives its threads one).
        ours.sa_flags = SA_SIGINFO | SA_ONSTACK;
        sigemptyset(&ours.sa_mask);
        sigaction(SIGNALS[i], &ours, &previous[i]);
    }
}

unsigned int loopcraft_guarded(loopcraft_body body, void *context) {
    pthread_once(&installed, install);
    sigjmp_buf here;
    sigjmp_buf *outer = landing;
    // 1: the signal mask is restored by the jump, so the signal is not left blocked.
    if (sigsetjmp(here, 1) != 0) {
        landing = outer;
        return (unsigned int)caught;
    }
    landing = &here;
    body(context);
    landing = outer;
    return 0;
}
