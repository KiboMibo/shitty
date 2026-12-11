// R3-qa event sender: drives the PRODUCT window for the hover (A7) and cmd+b
// measurements. No pixels are ever captured of the product window (CLAUDE.md:
// the product window is not shot); the evidence is the product's own -verbose
// stderr, which carries the grid on every hover line and on every re-count.
//
// Input discipline, paid for by T5/T6 (CLAUDE.md):
//   - chords and clicks go through CGEventPost, never osascript (cmd+1..9
//     posted via osascript never arrive and say nothing);
//   - the window rect is read from the WINDOW SERVER, not yabai (yabai lies
//     about frame.x), and re-read before EVERY event, never cached;
//   - a dry pointer move precedes the first real one (the first pointer
//     event on a fresh space is eaten);
//   - arrival is proved by the product's dump, not by the poster's rc.
//
// Build: clang -fobjc-arc -Wall -framework AppKit -framework ApplicationServices -o r3qaevents r3qaevents.m
// Run:   ./r3qaevents --pid PID --action hover-in|hover-out|cmdb|click|activate|rect

#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static const char* argStr(int argc, const char** argv, const char* key, const char* fallback) {
    for (int i = 1; i + 1 < argc; i += 1) { if (strcmp(argv[i], key) == 0) { return argv[i + 1]; } }
    return fallback;
}

// The product's main window: the largest on-screen window owned by the pid.
// Rect from the window server, re-read on every call.
static BOOL productRect(pid_t pid, CGRect* out, CGWindowID* widOut) {
    CFArrayRef const list = CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID);
    if (list == NULL) { return NO; }
    BOOL found = NO;
    CGFloat best = 0;
    const CFIndex n = CFArrayGetCount(list);
    for (CFIndex i = 0; i < n; i += 1) {
        CFDictionaryRef const d = (CFDictionaryRef)CFArrayGetValueAtIndex(list, i);
        CFNumberRef const pnum = (CFNumberRef)CFDictionaryGetValue(d, kCGWindowOwnerPID);
        pid_t owner = 0; if (pnum != NULL) { CFNumberGetValue(pnum, kCFNumberIntType, &owner); }
        if (owner != pid) { continue; }
        CFDictionaryRef const bd = (CFDictionaryRef)CFDictionaryGetValue(d, kCGWindowBounds);
        CGRect r = CGRectZero;
        if (bd == NULL || !CGRectMakeWithDictionaryRepresentation(bd, &r)) { continue; }
        const CGFloat area = r.size.width * r.size.height;
        if (area > best) {
            best = area; *out = r; found = YES;
            CFNumberRef const wnum = (CFNumberRef)CFDictionaryGetValue(d, kCGWindowNumber);
            if (wnum != NULL && widOut != NULL) { CFNumberGetValue(wnum, kCFNumberIntType, widOut); }
        }
    }
    CFRelease(list);
    return found;
}

static void postMove(CGPoint p) {
    CGEventRef const e = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, p, kCGMouseButtonLeft);
    CGEventPost(kCGHIDEventTap, e); CFRelease(e);
}

static void postClick(CGPoint p) {
    CGEventRef const down = CGEventCreateMouseEvent(NULL, kCGEventLeftMouseDown, p, kCGMouseButtonLeft);
    CGEventRef const up = CGEventCreateMouseEvent(NULL, kCGEventLeftMouseUp, p, kCGMouseButtonLeft);
    CGEventPost(kCGHIDEventTap, down); CFRelease(down);
    usleep(60000);
    CGEventPost(kCGHIDEventTap, up); CFRelease(up);
}

// cmd+b: keycode 11 is 'b' on every layout this machine ships; the chord is
// posted as flags-changed + key-down + key-up + flags-changed, the shape a
// real keyboard delivers.
static void postCmdB(void) {
    CGEventRef const flagsDown = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)0, true);
    CGEventSetFlags(flagsDown, kCGEventFlagMaskCommand);
    CGEventRef const down = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)11, true);
    CGEventSetFlags(down, kCGEventFlagMaskCommand);
    CGEventRef const up = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)11, false);
    CGEventSetFlags(up, kCGEventFlagMaskCommand);
    CGEventRef const flagsUp = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)0, false);
    CGEventSetFlags(flagsUp, (CGEventFlags)0);
    CGEventPost(kCGHIDEventTap, flagsDown); CFRelease(flagsDown);
    usleep(30000);
    CGEventPost(kCGHIDEventTap, down); CFRelease(down);
    usleep(60000);
    CGEventPost(kCGHIDEventTap, up); CFRelease(up);
    usleep(30000);
    CGEventPost(kCGHIDEventTap, flagsUp); CFRelease(flagsUp);
}

int main(int argc, const char** argv) {
    @autoreleasepool {
        const pid_t pid = (pid_t)atoi(argStr(argc, argv, "--pid", "0"));
        const char* const action = argStr(argc, argv, "--action", "rect");
        if (pid <= 0) { fprintf(stderr, "need --pid\n"); return 2; }

        if (strcmp(action, "activate") == 0) {
            NSRunningApplication* const app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
            const BOOL ok = [app activateWithOptions:0];
            printf("activate pid=%d ok=%d\n", (int)pid, (int)ok);
            return ok ? 0 : 1;
        }

        CGRect r; CGWindowID wid = 0;
        if (!productRect(pid, &r, &wid)) { fprintf(stderr, "no on-screen window for pid %d\n", (int)pid); return 1; }
        printf("rect wid=%u %.0fx%.0f@%.0f,%.0f (window server, re-read)\n",
               (unsigned)wid, r.size.width, r.size.height, r.origin.x, r.origin.y);

        if (strcmp(action, "rect") == 0) { return 0; }
        if (strcmp(action, "hover-in") == 0) {
            // Into the title bar strip: the hover tracker covers exactly the
            // titlebar container (A7), the top ~28 pt of the window.
            const CGPoint dry = CGPointMake(r.origin.x - 60, r.origin.y - 60);
            const CGPoint in = CGPointMake(r.origin.x + r.size.width / 2, r.origin.y + 12);
            postMove(dry); usleep(120000);
            // re-read: the server's answer can move between events (T6)
            if (!productRect(pid, &r, &wid)) { return 1; }
            postMove(CGPointMake(r.origin.x + r.size.width / 2, r.origin.y + 12));
            printf("hover-in posted to %.0f,%.0f\n", in.x, in.y);
            return 0;
        }
        if (strcmp(action, "hover-out") == 0) {
            const CGPoint out = CGPointMake(r.origin.x + r.size.width / 2, r.origin.y + r.size.height / 2);
            postMove(out);
            printf("hover-out posted to %.0f,%.0f\n", out.x, out.y);
            return 0;
        }
        if (strcmp(action, "click") == 0) {
            const CGPoint dry = CGPointMake(r.origin.x - 60, r.origin.y - 60);
            postMove(dry); usleep(120000);
            if (!productRect(pid, &r, &wid)) { return 1; }
            const CGPoint c = CGPointMake(r.origin.x + r.size.width / 2, r.origin.y + r.size.height / 2);
            postClick(c);
            printf("click posted to %.0f,%.0f\n", c.x, c.y);
            return 0;
        }
        if (strcmp(action, "cmdb") == 0) {
            postCmdB();
            printf("cmd+b posted (keycode 11, command flag)\n");
            return 0;
        }
        fprintf(stderr, "unknown action %s\n", action);
        return 2;
    }
}
