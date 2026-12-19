/*
 * C ABI test suite for 9B.5 — instance-scoped `ui::spawn` task scopes,
 * executor turns, cancellation on unmount, drain across frames, root-exit
 * drain, and async-state rendering (STATE_MODEL §8, §9, §10, §13.1; UI_LANGUAGE
 * §7.4.2).  Compiled and executed by `tests/spawn_abi_smoke.rs` as one
 * translation unit with `nxr_core.c` and `nxr_ui.c`, under ASan + LSan.
 *
 * Manual futures stand in for worker-backed awaits (STATE_MODEL §12): the
 * `busy` gate models a worker that is still running (the future stays pending
 * even when cancelled), and the `ready` gate models an await on input.
 */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "nxr_ui.h"

/* `remote_t` is an enum-backed async state (STATE_MODEL §9): Loading, Ready,
 * or Error(code), stored in an ordinary State<T> slot. */
typedef struct {
    int32_t tag;
    int32_t value;
} remote_t;

enum { R_LOADING = 0, R_READY = 1, R_ERROR = 2 };

/* -- observation counters (reset per scenario) ---------------------------- */

static int g_polls;
static int g_cancel_seen;
static int g_writes;
static int g_task_drops;
static int g_child_drops;
static int g_child_unmounts;
static int g_noop_polls;
static int g_noop_drops;
static int g_owned_drops;
static int g_busy;
static int g_ready;
static int g_child_mode;

static uint64_t g_state;
static uint64_t g_show;
static uint64_t g_child_state;
static uint64_t g_child_ctx;

static void reset_counters(void) {
    g_polls = 0;
    g_cancel_seen = 0;
    g_writes = 0;
    g_task_drops = 0;
    g_child_drops = 0;
    g_child_unmounts = 0;
    g_noop_polls = 0;
    g_noop_drops = 0;
    g_owned_drops = 0;
    g_busy = 0;
    g_ready = 0;
    g_child_mode = 0;
    g_state = 0;
    g_show = 0;
    g_child_state = 0;
    g_child_ctx = 0;
}

/* -- tree helpers --------------------------------------------------------- */

static nx_str lit(const char *s) {
    nx_str r;
    r.ptr = (const uint8_t *)s;
    r.len = strlen(s);
    return r;
}

static uint64_t make_text(uint64_t ctx, const char *s) {
    nx_ui_prop p[1];
    p[0].name = "text";
    p[0].kind = NX_UIV_STR;
    p[0].v.s = lit(s);
    return nx_ui_element(ctx, "Text", 1, p);
}

static uint64_t make_col(uint64_t ctx, uint64_t *kids, size_t nkids) {
    nx_vec_raw raw;
    raw.ptr = kids;
    raw.len = nkids;
    raw.cap = nkids;
    nx_ui_prop p[1];
    p[0].name = "children";
    p[0].kind = NX_UIV_NODES;
    p[0].v.nodes = raw;
    return nx_ui_element(ctx, "Column", 1, p);
}

/* Static literals only: element text is borrowed for the life of the tree. */
static const char *status_label(int32_t tag) {
    switch (tag) {
    case R_READY:
        return "Ready";
    case R_ERROR:
        return "Error";
    default:
        return "Loading";
    }
}

static uint64_t status_node(uint64_t ctx, remote_t r) {
    return make_text(ctx, status_label(r.tag));
}

static bool node_has_text(uint64_t node, const char *s) {
    const nx_ui_node_rec *rec = nxui_node(node);
    if (rec == NULL) {
        return false;
    }
    if (strcmp(rec->kind, "Text") == 0) {
        for (size_t i = 0; i < rec->nprops; i++) {
            const nx_ui_prop *p = &rec->props[i];
            if (p->kind == NX_UIV_STR && strcmp(p->name, "text") == 0 &&
                p->v.s.len == strlen(s) &&
                memcmp(p->v.s.ptr, s, p->v.s.len) == 0) {
                return true;
            }
        }
    }
    for (size_t i = 0; i < rec->nchildren; i++) {
        if (node_has_text(rec->children[i], s)) {
            return true;
        }
    }
    return false;
}

static void noop_event(nx_ui_event *out) {
    uint64_t zero = 0;
    /* Target 0 is not in the committed tree: the event is discarded. */
    *out = nx_ui_event_make(0, "on_noop", &zero, sizeof zero, NULL);
}

/* -- manual future: load a status into a state slot ----------------------- */

typedef struct {
    uint64_t state;
    int32_t outcome;   /* tag to write on success */
    int32_t value;
    const int *busy;   /* worker gate: pending while set, even if cancelled */
    const int *ready;  /* await gate: pending until set; NULL = no await */
} load_env;

/* Cancellation is observed at the await point: a cancelled future completes
 * without writing (STATE_MODEL §7.4.2 / UI_LANGUAGE §7.4.2). */
static int load_poll(void *opaque, bool cancelled) {
    load_env *e = (load_env *)opaque;
    g_polls++;
    if (e->busy != NULL && *e->busy) {
        return NX_UI_TASK_PENDING;
    }
    if (cancelled) {
        g_cancel_seen++;
        return NX_UI_TASK_READY;
    }
    if (e->ready != NULL && !*e->ready) {
        return NX_UI_TASK_PENDING;
    }
    remote_t r;
    r.tag = e->outcome;
    r.value = e->value;
    nx_ui_state_write(e->state, &r, sizeof r);
    g_writes++;
    return NX_UI_TASK_READY;
}

static void load_drop(void *opaque) {
    (void)opaque;
    g_task_drops++;
}

/* Mount hook that spawns one load future on its instance scope (§8.1). */
typedef struct {
    uint64_t ctx;
    load_env task;
} spawn_hook_env;

static void spawn_load_adapter(void *opaque) {
    const spawn_hook_env *e = (const spawn_hook_env *)opaque;
    nx_ui_spawn(e->ctx, load_poll, load_drop, &e->task, sizeof e->task);
}

static void register_spawn_on_mount(uint64_t ctx, load_env task) {
    spawn_hook_env env;
    env.ctx = ctx;
    env.task = task;
    nx_ui_hook_set_erased(ctx, NX_UI_HOOK_MOUNT, spawn_load_adapter, NULL, &env,
                          sizeof env);
}

/* -- state drop observation (owned slot teardown) ------------------------- */

static void child_state_drop(void *p) {
    (void)p;
    g_child_drops++;
}

/* -- scenario A/A2: spawn on mount -> completion -> state write -> re-render */

static load_env g_scenario_task;

static uint64_t render_a_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    g_state = nx_ui_state_slot(ctx, 0, sizeof(remote_t));
    remote_t cur = {R_LOADING, 0};
    if (nx_ui_state_is_fresh(g_state)) {
        nx_ui_state_initialize(g_state, &cur, sizeof cur);
    } else {
        nx_ui_state_read(g_state, &cur, sizeof cur);
    }
    g_scenario_task.state = g_state;
    register_spawn_on_mount(ctx, g_scenario_task);
    uint64_t kids[1] = {status_node(nx_ui_context_child(ctx, 0, 0), cur)};
    uint64_t col = make_col(nx_ui_context_child(ctx, 1, 0), kids, 1);
    nx_ui_render_commit(ctx);
    return col;
}

typedef struct {
    int step;
    const char *expect_after;
} frame_host;

static int pump_a(void *host, nx_ui_event *out) {
    frame_host *h = (frame_host *)host;
    uint64_t root = nx_ui_tree_root();
    h->step++;
    if (h->step == 1) {
        /* Mounted: the future is spawned but not yet polled (no frame ran). */
        assert(nx_ui_task_live_count() == 1);
        assert(g_polls == 0);
        assert(node_has_text(root, "Loading"));
        noop_event(out);
        return 1;
    }
    if (h->step == 2) {
        /* One frame tick: the future completed, wrote the state, and the
         * owner re-rendered with the new branch in the same tick. */
        assert(g_polls == 1);
        assert(g_writes == 1);
        assert(g_task_drops == 1);
        assert(nx_ui_task_live_count() == 0);
        assert(nx_ui_task_draining_count() == 0);
        assert(node_has_text(root, h->expect_after));
        assert(!node_has_text(root, "Loading"));
        return 0;
    }
    return 0;
}

static void scenario_spawn_completes(int32_t outcome, int32_t value,
                                     const char *expect_after) {
    reset_counters();
    g_scenario_task.state = 0;
    g_scenario_task.outcome = outcome;
    g_scenario_task.value = value;
    g_scenario_task.busy = NULL;
    g_scenario_task.ready = NULL;
    frame_host host = {0, expect_after};
    uint64_t root = nx_ui_context_root();
    int rc = nx_ui_run(root, render_a_root, NULL, NULL, 0, pump_a, &host);
    assert(rc == 0);
    assert(host.step == 2);
    assert(g_cancel_seen == 0);
    assert(g_task_drops == 1);
    assert(nx_ui_task_live_count() == 0);
}

/* -- scenario C: cancel on unmount, drain across frames ------------------- */

static uint64_t render_child(nx_ui_component_id ctx, void *opaque);

static uint64_t render_root_show(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    g_show = nx_ui_state_slot(ctx, 0, sizeof(int32_t));
    int32_t show = 1;
    if (nx_ui_state_is_fresh(g_show)) {
        nx_ui_state_initialize(g_show, &show, sizeof show);
    } else {
        nx_ui_state_read(g_show, &show, sizeof show);
    }
    uint64_t kids[3];
    size_t n = 0;
    kids[n++] = make_text(nx_ui_context_child(ctx, 2, 0), "root");
    if (show != 0) {
        g_child_ctx = nx_ui_context_child(ctx, 1, 0);
        nx_ui_component_register(g_child_ctx, render_child, NULL, NULL, 0);
        kids[n++] = render_child(g_child_ctx, NULL);
    }
    uint64_t col = make_col(nx_ui_context_child(ctx, 3, 0), kids, n);
    nx_ui_render_commit(ctx);
    return col;
}

/* Child unmount observation, and a mount-time spawn gated on a busy worker.
 * In mode 1 the child instead spawns from its on-unmount hook (scenario E). */
static void count_child_unmount(void *opaque) {
    (void)opaque;
    g_child_unmounts++;
}

typedef struct {
    uint64_t ctx;
    int dummy;
} noop_hook_env;

static int noop_poll(void *env, bool cancelled) {
    (void)env;
    (void)cancelled;
    g_noop_polls++;
    return NX_UI_TASK_READY;
}

static void noop_drop(void *env) {
    (void)env;
    g_noop_drops++;
}

static void spawn_noop_adapter(void *opaque) {
    const noop_hook_env *e = (const noop_hook_env *)opaque;
    nx_ui_spawn(e->ctx, noop_poll, noop_drop, &e->dummy, sizeof e->dummy);
}

static uint64_t render_child(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    g_child_state = nx_ui_state_slot_with_drop(ctx, 0, sizeof(remote_t),
                                               child_state_drop);
    remote_t cur = {R_LOADING, 0};
    if (nx_ui_state_is_fresh(g_child_state)) {
        nx_ui_state_initialize(g_child_state, &cur, sizeof cur);
    } else {
        nx_ui_state_read(g_child_state, &cur, sizeof cur);
    }
    if (g_child_mode == 0) {
        load_env task;
        task.state = g_child_state;
        task.outcome = R_READY;
        task.value = 5;
        task.busy = &g_busy;
        task.ready = NULL;
        register_spawn_on_mount(ctx, task);
        nx_ui_hook_set_erased(ctx, NX_UI_HOOK_UNMOUNT, count_child_unmount,
                              NULL, NULL, 0);
    } else {
        noop_hook_env env;
        env.ctx = ctx;
        env.dummy = 0;
        nx_ui_hook_set_erased(ctx, NX_UI_HOOK_UNMOUNT, spawn_noop_adapter,
                              NULL, &env, sizeof env);
    }
    uint64_t node = status_node(nx_ui_context_child(ctx, 0, 0), cur);
    nx_ui_render_commit(ctx);
    return node;
}

static void host_set_show(int32_t v) {
    nx_ui_state_write(g_show, &v, sizeof v);
}

static int pump_c(void *host, nx_ui_event *out) {
    frame_host *h = (frame_host *)host;
    uint64_t root = nx_ui_tree_root();
    h->step++;
    switch (h->step) {
    case 1:
        assert(g_child_state != 0);
        assert(nx_ui_task_live_count() == 1);
        assert(g_polls == 0);
        noop_event(out);
        return 1;
    case 2:
        /* Frame 1 polled the child's future: still awaiting the busy worker. */
        assert(g_polls == 1);
        assert(g_cancel_seen == 0);
        assert(nx_ui_task_draining_count() == 0);
        host_set_show(0); /* host write: root dirty for the next frame */
        noop_event(out);
        return 1;
    case 3: {
        /* Frame 2: child identity disappeared -> cancelled, unmount hook ran,
         * slots retired to the draining scope, not dropped. */
        assert(g_child_unmounts == 1);
        assert(!node_has_text(root, "Loading"));
        assert(nx_ui_task_draining_count() == 1);
        assert(nx_ui_task_live_count() == 1);
        assert(g_child_drops == 0);
        remote_t seen;
        nx_ui_state_read(g_child_state, &seen, sizeof seen);
        assert(seen.tag == R_LOADING);
        /* Writes to a draining slot are accepted but mark nothing dirty. */
        remote_t late = {R_READY, 99};
        nx_ui_state_write(g_child_state, &late, sizeof late);
        assert(nx_ui_dirty_count() == 0);
        noop_event(out);
        return 1;
    }
    case 4:
        /* Frame 3: still busy -> polled with cancelled set, still pending. */
        assert(g_polls == 3);
        assert(g_cancel_seen == 0);
        assert(nx_ui_task_draining_count() == 1);
        assert(g_child_drops == 0);
        g_busy = 0;
        noop_event(out);
        return 1;
    case 5:
        /* Frame 4: worker finished; the cancelled future completed without
         * writing; its scope drained and the retired slots dropped once. */
        assert(g_cancel_seen == 1);
        assert(g_writes == 0);
        assert(g_child_drops == 1);
        assert(nx_ui_task_draining_count() == 0);
        assert(nx_ui_task_live_count() == 0);
        return 0;
    default:
        return 0;
    }
}

static void scenario_cancel_on_unmount_drains_across_frames(void) {
    reset_counters();
    g_busy = 1; /* the child's worker is still running at mount */
    frame_host host = {0, NULL};
    uint64_t root = nx_ui_context_root();
    int rc = nx_ui_run(root, render_root_show, NULL, NULL, 0, pump_c, &host);
    assert(rc == 0);
    assert(host.step == 5);
    /* After the run: shutdown dropped nothing extra (no double drop). */
    assert(g_child_drops == 1);
    assert(g_task_drops == 1);
}

/* -- scenario D: identity re-mounts while the old instance is draining ---- */

static uint64_t g_old_child_state;

static int pump_d(void *host, nx_ui_event *out) {
    frame_host *h = (frame_host *)host;
    uint64_t root = nx_ui_tree_root();
    h->step++;
    switch (h->step) {
    case 1:
        assert(nx_ui_task_live_count() == 1);
        noop_event(out);
        return 1;
    case 2:
        host_set_show(0);
        noop_event(out);
        return 1;
    case 3: {
        /* Draining old instance; now a retired-slot write and a re-show. */
        assert(nx_ui_task_draining_count() == 1);
        g_old_child_state = g_child_state;
        remote_t late = {R_READY, 99};
        nx_ui_state_write(g_child_state, &late, sizeof late);
        assert(nx_ui_dirty_count() == 0);
        host_set_show(1);
        noop_event(out);
        return 1;
    }
    case 4: {
        /* Frame 3: the same identity mounted again: fresh slot (not the
         * retired 99), a new future on a new scope, old one still draining. */
        assert(g_child_state != g_old_child_state);
        remote_t fresh;
        nx_ui_state_read(g_child_state, &fresh, sizeof fresh);
        assert(fresh.tag == R_LOADING && fresh.value == 0);
        assert(node_has_text(root, "Loading"));
        assert(nx_ui_task_draining_count() == 1);
        assert(nx_ui_task_live_count() == 2);
        g_busy = 0;
        noop_event(out);
        return 1;
    }
    case 5:
        /* Frame 4: old future completes (cancelled, no write), old slots drop;
         * the new future writes Ready and the child re-renders. */
        assert(g_cancel_seen == 1);
        assert(g_writes == 1);
        assert(g_child_drops == 1);
        assert(node_has_text(root, "Ready"));
        assert(nx_ui_task_live_count() == 0);
        assert(nx_ui_task_draining_count() == 0);
        return 0;
    default:
        return 0;
    }
}

static void scenario_remount_while_draining(void) {
    reset_counters();
    g_child_mode = 0;
    g_busy = 1; /* the old and the new worker are both still running */
    frame_host host = {0, NULL};
    uint64_t root = nx_ui_context_root();
    int rc = nx_ui_run(root, render_root_show, NULL, NULL, 0, pump_d, &host);
    assert(rc == 0);
    assert(host.step == 5);
    /* Old slot dropped once at drain; the re-mounted slot once at shutdown. */
    assert(g_child_drops == 2);
    assert(g_task_drops == 2);
}

/* -- scenario E: spawn from the on-unmount hook is a no-op ---------------- */

static int pump_e(void *host, nx_ui_event *out) {
    frame_host *h = (frame_host *)host;
    h->step++;
    switch (h->step) {
    case 1:
        assert(g_child_state != 0);
        host_set_show(0);
        noop_event(out);
        return 1;
    case 2:
        /* The unmount hook's spawn was dropped unpolled, never run. */
        assert(g_noop_drops == 1);
        assert(g_noop_polls == 0);
        assert(nx_ui_task_live_count() == 0);
        assert(nx_ui_task_draining_count() == 0);
        assert(g_child_drops == 1); /* no tasks: slots drop immediately */
        return 0;
    default:
        return 0;
    }
}

static void scenario_unmount_spawn_is_noop(void) {
    reset_counters();
    g_child_mode = 1;
    frame_host host = {0, NULL};
    uint64_t root = nx_ui_context_root();
    int rc = nx_ui_run(root, render_root_show, NULL, NULL, 0, pump_e, &host);
    assert(rc == 0);
    assert(host.step == 2);
    assert(g_noop_drops == 1);
    assert(g_noop_polls == 0);
}

/* -- scenario F: root exit drains a pending task -------------------------- */

static uint64_t render_f_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    g_state = nx_ui_state_slot(ctx, 0, sizeof(remote_t));
    remote_t cur = {R_LOADING, 0};
    if (nx_ui_state_is_fresh(g_state)) {
        nx_ui_state_initialize(g_state, &cur, sizeof cur);
    } else {
        nx_ui_state_read(g_state, &cur, sizeof cur);
    }
    load_env task;
    task.state = g_state;
    task.outcome = R_READY;
    task.value = 3;
    task.busy = NULL;
    task.ready = &g_ready; /* input never arrives */
    register_spawn_on_mount(ctx, task);
    uint64_t kids[1] = {status_node(nx_ui_context_child(ctx, 0, 0), cur)};
    uint64_t col = make_col(nx_ui_context_child(ctx, 1, 0), kids, 1);
    nx_ui_render_commit(ctx);
    return col;
}

static int pump_f(void *host, nx_ui_event *out) {
    frame_host *h = (frame_host *)host;
    h->step++;
    if (h->step == 1) {
        noop_event(out);
        return 1;
    }
    if (h->step == 2) {
        /* One frame: the awaiting future stayed pending, nothing was written. */
        assert(g_polls == 1);
        assert(g_writes == 0);
        assert(nx_ui_task_live_count() == 1);
        return 0; /* host termination: root exit */
    }
    return 0;
}

static void scenario_root_exit_drains_pending(void) {
    reset_counters();
    frame_host host = {0, NULL};
    uint64_t root = nx_ui_context_root();
    int rc = nx_ui_run(root, render_f_root, NULL, NULL, 0, pump_f, &host);
    assert(rc == 0);
    /* Root exit cancelled the future; it completed without writing. */
    assert(g_cancel_seen == 1);
    assert(g_writes == 0);
    assert(g_task_drops == 1);
    assert(nx_ui_task_live_count() == 0);
    assert(nx_ui_task_draining_count() == 0);
}

/* -- scenario H: owned enum-backed state, error via state write drop ------ */

typedef struct {
    int32_t tag;
    char *msg;
} owned_remote_t;

static void owned_drop(void *p) {
    owned_remote_t *o = (owned_remote_t *)p;
    free(o->msg);
    o->msg = NULL;
    g_owned_drops++;
}

static char *dup_cstr(const char *s) {
    size_t n = strlen(s) + 1;
    char *out = (char *)malloc(n);
    assert(out != NULL);
    memcpy(out, s, n);
    return out;
}

typedef struct {
    uint64_t state;
} owned_env;

static int owned_error_poll(void *opaque, bool cancelled) {
    owned_env *e = (owned_env *)opaque;
    if (cancelled) {
        g_cancel_seen++;
        return NX_UI_TASK_READY;
    }
    owned_remote_t v;
    v.tag = R_ERROR;
    v.msg = dup_cstr("boom");
    nx_ui_state_write_drop(e->state, &v, sizeof v); /* drops Loading first */
    g_writes++;
    return NX_UI_TASK_READY;
}

static void owned_task_drop(void *opaque) {
    (void)opaque;
    g_task_drops++;
}

typedef struct {
    uint64_t ctx;
    owned_env task;
} owned_hook_env;

static void owned_spawn_adapter(void *opaque) {
    const owned_hook_env *e = (const owned_hook_env *)opaque;
    nx_ui_spawn(e->ctx, owned_error_poll, owned_task_drop, &e->task,
                sizeof e->task);
}

static uint64_t g_owned_state;

static uint64_t render_h_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    g_owned_state = nx_ui_state_slot_with_drop(ctx, 0, sizeof(owned_remote_t),
                                               owned_drop);
    owned_remote_t cur;
    if (nx_ui_state_is_fresh(g_owned_state)) {
        cur.tag = R_LOADING;
        cur.msg = NULL;
        nx_ui_state_initialize(g_owned_state, &cur, sizeof cur);
    } else {
        nx_ui_state_read(g_owned_state, &cur, sizeof cur);
    }
    owned_hook_env env;
    env.ctx = ctx;
    env.task.state = g_owned_state;
    nx_ui_hook_set_erased(ctx, NX_UI_HOOK_MOUNT, owned_spawn_adapter, NULL,
                          &env, sizeof env);
    remote_t view;
    view.tag = cur.tag;
    view.value = 0;
    uint64_t kids[1] = {status_node(nx_ui_context_child(ctx, 0, 0), view)};
    uint64_t col = make_col(nx_ui_context_child(ctx, 1, 0), kids, 1);
    nx_ui_render_commit(ctx);
    return col;
}

static int pump_h(void *host, nx_ui_event *out) {
    frame_host *h = (frame_host *)host;
    h->step++;
    if (h->step == 1) {
        noop_event(out);
        return 1;
    }
    if (h->step == 2) {
        assert(g_writes == 1);
        assert(g_owned_drops == 1); /* the Loading value, dropped on write */
        assert(node_has_text(nx_ui_tree_root(), "Error"));
        return 0;
    }
    return 0;
}

static void scenario_owned_error_drops_once(void) {
    reset_counters();
    frame_host host = {0, NULL};
    uint64_t root = nx_ui_context_root();
    int rc = nx_ui_run(root, render_h_root, NULL, NULL, 0, pump_h, &host);
    assert(rc == 0);
    /* Shutdown dropped the Error value (and its message) exactly once. */
    assert(g_owned_drops == 2);
    assert(g_task_drops == 1);
}

/* -- probe: a task that ignores cancellation fails the bounded drain ------ */

static int pump_probe(void *host, nx_ui_event *out) {
    frame_host *h = (frame_host *)host;
    h->step++;
    if (h->step == 1) {
        noop_event(out);
        return 1;
    }
    return 0; /* root exit while the worker is still busy */
}

static int run_undrained_probe(void) {
    reset_counters();
    g_child_mode = 0;
    g_busy = 1; /* worker never finishes: cancellation is ignored */
    frame_host host = {0, NULL};
    uint64_t root = nx_ui_context_root();
    /* Expected: shutdown aborts with "did not drain" after the bounded turns. */
    (void)nx_ui_run(root, render_root_show, NULL, NULL, 0, pump_probe, &host);
    return 0;
}

/* -- scenario G: zero-size environment never reaches the drop glue ------- */

static int zero_poll(void *env, bool cancelled) {
    (void)cancelled;
    g_polls++;
    assert(env == NULL); /* zero-size env: no storage, no glue */
    return NX_UI_TASK_READY;
}

static void zero_drop(void *env) {
    (void)env;
    g_task_drops++;
}

static uint64_t g_zero_ctx;

static void zero_mount_adapter(void *opaque) {
    (void)opaque;
    nx_ui_spawn(g_zero_ctx, zero_poll, zero_drop, NULL, 0);
}

static uint64_t render_g_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    g_zero_ctx = ctx;
    nx_ui_hook_set_erased(ctx, NX_UI_HOOK_MOUNT, zero_mount_adapter, NULL,
                          NULL, 0);
    uint64_t kids[1] = {make_text(nx_ui_context_child(ctx, 0, 0), "Zero")};
    uint64_t col = make_col(nx_ui_context_child(ctx, 1, 0), kids, 1);
    nx_ui_render_commit(ctx);
    return col;
}

static int pump_g(void *host, nx_ui_event *out) {
    frame_host *h = (frame_host *)host;
    h->step++;
    if (h->step == 1) {
        assert(nx_ui_task_live_count() == 1);
        noop_event(out);
        return 1;
    }
    /* Frame 1 polled the zero-size task to completion; no glue ran. */
    assert(g_polls == 1);
    assert(g_task_drops == 0);
    assert(nx_ui_task_live_count() == 0);
    return 0;
}

static void scenario_zero_env_task(void) {
    reset_counters();
    frame_host host = {0, NULL};
    uint64_t root = nx_ui_context_root();
    int rc = nx_ui_run(root, render_g_root, NULL, NULL, 0, pump_g, &host);
    assert(rc == 0);
    assert(host.step == 2);
    assert(g_task_drops == 0);
}

/* Detached spawn with a zero-size environment: dropped unpolled, no glue,
 * no NULL dereference (the runtime must not call glue with a NULL env). */
static void zero_detach_adapter(void *opaque) {
    (void)opaque;
    nx_ui_spawn(g_zero_ctx, zero_poll, zero_drop, NULL, 0);
}

static int pump_g2(void *host, nx_ui_event *out) {
    frame_host *h = (frame_host *)host;
    h->step++;
    if (h->step == 1) {
        nx_ui_hook_set_erased(g_zero_ctx, NX_UI_HOOK_UNMOUNT,
                              zero_detach_adapter, NULL, NULL, 0);
        host_set_show(0);
        noop_event(out);
        return 1;
    }
    return 0;
}

static uint64_t render_g2_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    g_show = nx_ui_state_slot(ctx, 0, sizeof(int32_t));
    int32_t show = 1;
    if (nx_ui_state_is_fresh(g_show)) {
        nx_ui_state_initialize(g_show, &show, sizeof show);
    } else {
        nx_ui_state_read(g_show, &show, sizeof show);
    }
    uint64_t kids[1];
    size_t n = 0;
    if (show != 0) {
        uint64_t child = nx_ui_context_child(ctx, 1, 0);
        g_zero_ctx = child;
        nx_ui_component_register(child, render_g_root, NULL, NULL, 0);
        kids[n++] = render_g_root(child, NULL);
    }
    uint64_t col = make_col(nx_ui_context_child(ctx, 2, 0), kids, n);
    nx_ui_render_commit(ctx);
    return col;
}

static void scenario_zero_env_detached(void) {
    reset_counters();
    frame_host host = {0, NULL};
    uint64_t root = nx_ui_context_root();
    int rc = nx_ui_run(root, render_g2_root, NULL, NULL, 0, pump_g2, &host);
    assert(rc == 0);
    assert(host.step == 2);
    /* Only the mount-time task was polled; the unmount-time spawn was a
     * detached no-op and never reached poll. */
    assert(g_polls == 1);
    assert(g_task_drops == 0);
    assert(nx_ui_task_live_count() == 0);
}

/* -- main ----------------------------------------------------------------- */

int main(int argc, char **argv) {
    if (argc == 2 && strcmp(argv[1], "--undrained-shutdown") == 0) {
        return run_undrained_probe();
    }

    /* No tasks, no render: an executor turn is an empty no-op. */
    assert(nx_ui_task_poll_turn() == 0);

    scenario_spawn_completes(R_READY, 42, "Ready");
    scenario_spawn_completes(R_ERROR, 7, "Error");
    scenario_cancel_on_unmount_drains_across_frames();
    scenario_remount_while_draining();
    scenario_unmount_spawn_is_noop();
    scenario_root_exit_drains_pending();
    scenario_owned_error_drops_once();
    scenario_zero_env_task();
    scenario_zero_env_detached();

    printf("UI_SPAWN_OK\n");
    return 0;
}
