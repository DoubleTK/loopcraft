// A stand-in macOS VST3 binary for the loader's tests, built by them with the system's C compiler.
// It notes each of its lifecycle calls, one per line, in the file named by LOG. NO_FACTORY_EXPORT
// leaves out GetPluginFactory; NULL_FACTORY hands out no factory.
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static void note(const char *what) {
    FILE *log = fopen(LOG, "a");
    if (log != NULL) {
        fprintf(log, "%s\n", what);
        fclose(log);
    }
}

__attribute__((visibility("default"))) int bundleEntry(void *bundle) {
    note(bundle != NULL ? "entry" : "entry without a bundle");
    return 1;
}

__attribute__((visibility("default"))) int bundleExit(void) {
    note("exit");
    return 1;
}

#ifndef NO_FACTORY_EXPORT
typedef int32_t tresult;
typedef struct {
    char cid[16];
    int32_t cardinality;
    char category[32];
    char name[64];
} PClassInfo;

struct Factory;
typedef struct {
    tresult (*queryInterface)(struct Factory *, const char *, void **);
    uint32_t (*addRef)(struct Factory *);
    uint32_t (*release)(struct Factory *);
    tresult (*getFactoryInfo)(struct Factory *, void *);
    int32_t (*countClasses)(struct Factory *);
    tresult (*getClassInfo)(struct Factory *, int32_t, PClassInfo *);
    tresult (*createInstance)(struct Factory *, const char *, const char *, void **);
} FactoryVtbl;
typedef struct Factory {
    const FactoryVtbl *vtbl;
    uint32_t refs;
} Factory;

static tresult query(Factory *self, const char *iid, void **obj) {
    (void)self;
    (void)iid;
    *obj = NULL;
    return -1;
}
static uint32_t add_ref(Factory *self) { return ++self->refs; }
static uint32_t release(Factory *self) {
    if (--self->refs == 0) {
        note("factory released");
    }
    return self->refs;
}
static tresult factory_info(Factory *self, void *info) {
    (void)self;
    (void)info;
    return 1;
}
static int32_t count(Factory *self) {
    (void)self;
    return 1;
}
static tresult class_info(Factory *self, int32_t index, PClassInfo *info) {
    (void)self;
    if (index != 0) {
        return 1;
    }
    memset(info, 0, sizeof *info);
    memcpy(info->cid, "loopcraft-fixtur", 16);
    strcpy(info->category, "Audio Module Class");
    strcpy(info->name, "Stand-in");
    return 0;
}
static tresult create(Factory *self, const char *cid, const char *iid, void **obj) {
    (void)self;
    (void)cid;
    (void)iid;
    *obj = NULL;
    return 1;
}
static const FactoryVtbl VTBL = {query, add_ref, release, factory_info, count, class_info, create};
static Factory factory = {&VTBL, 0};

__attribute__((visibility("default"))) void *GetPluginFactory(void) {
#ifdef NULL_FACTORY
    return NULL;
#else
    factory.refs++;
    return &factory;
#endif
}
#endif
