/* Leaves a word behind when the helper crashes while a model loads on the graphics card, so the
 * next start can tell a crash from Iris being closed, updated or switched off in the middle. */
#ifndef IRIS_CRASH_MARK_H
#define IRIS_CRASH_MARK_H

#ifdef __cplusplus
extern "C" {
#endif

/* From now on a crash (an abort, llama.cpp's own included, or an unhandled fault) adds the line
 * "crashed=1" to the file at `path` (UTF-8), if the file is still there. Being ended from outside
 * adds nothing. Not counted as a crash: a page of the model file that couldn't be read. */
void iris_crash_mark_arm(const char * path);

/* Back to how it was. Safe to call twice. */
void iris_crash_mark_disarm(void);

#ifdef __cplusplus
}
#endif

#endif
