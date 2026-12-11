// R2-qa probe: the two things wave-2 review could not close headless.
//
//   scene focus   - what the glass backdrop does when the window loses focus,
//                   against the frosted branch held Active (the product) and
//                   the frosted branch left at FollowsWindowActiveState (the
//                   positive control that MUST change, or the harness is blind).
//                   Two levels are measured separately: window resigns key
//                   (app still active) and app resigns active (a second
//                   instance of this same binary activates itself). Focus loss
//                   is witnessed by notifications AND by reading isKeyWindow /
//                   isActive at every shot - a posted event that never arrived
//                   would otherwise look like "glass holds state" (CLAUDE.md,
//                   T5: the frame after an event proves nothing alone).
//
//   scene corners - the macOS 27 cornerConfiguration override the product
//                   ships (PltGlassView: containerConcentricRadiusWithMinimum,
//                   TerminalGlassStripView: concentric top / square bottom).
//                   effectiveCornerRadii is printed from the LIVE tree, the
//                   T9 acceptance way, in a titled and a borderless window.
//                   Then the two R2-test survivors (З-1: floor->0.0, dropped
//                   invalidateCornerConfiguration) are reproduced live so the
//                   numbers they would change are named, not guessed.
//
// Capture discipline follows CLAUDE.md, paid for by T3/T4/T6/T7:
//   - the backdrop is MY OWN full-screen opaque window at level 0, directly
//     below the probe window (level -1 does not composite through glass; T7);
//   - the capture rect is the probe window's rect AS THE WINDOW SERVER
//     REPORTS IT, re-read before every shot, never cached (T6), grown by a
//     40 pt ring of my own backdrop so ringcheck has a field to read;
//   - before every shot the whole on-screen window stack is walked, and if
//     anything that is not mine sits above my backdrop and intersects the
//     capture rect, THE SHOT IS NOT TAKEN. Mechanical, not advisory (T7);
//   - screencapture -R silently clips at the screen edge, so the requested
//     rect and the window rect are written next to every frame and checked.
//
// Nothing here is ever pointed at a product window. The only product run this
// task does is a separate -verbose stderr read (no pixels), done outside this
// probe so it cannot steal focus mid-measurement.
//
// Build: clang -fobjc-arc -framework AppKit -framework QuartzCore -o r2qaprobe r2qaprobe.m
// Run:   ./r2qaprobe --scene focus --backdrop glass --field 0.10 --out out --tag g-dark

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#if defined(MAC_OS_VERSION_26_0) && MAC_OS_X_VERSION_MAX_ALLOWED >= MAC_OS_VERSION_26_0
#define R2QA_SDK_26 1
#else
#define R2QA_SDK_26 0
#endif
#if defined(MAC_OS_VERSION_27_0) && MAC_OS_X_VERSION_MAX_ALLOWED >= MAC_OS_VERSION_27_0
#define R2QA_SDK_27 1
#else
#define R2QA_SDK_27 0
#endif

static const CGFloat kProbeW = 900;
static const CGFloat kProbeH = 560;
static const CGFloat kRing = 40;          // ring of my own backdrop around the window
static const CGFloat kWindowRadius = 12;  // -quickCornerRadius default, the concentric floor

static FILE* gLog = NULL;

// ------------------------------------------------------------- my own windows

// Borderless windows do not become key by default; the product's PltWindow
// answers YES, and the focus measurement needs a window that CAN hold and
// lose key, so this replica does the same.
@interface R2QAWindow : NSWindow
@end
@implementation R2QAWindow
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return YES; }
@end

// The synthetic field: one flat colour plus a black hairline every 8 points.
// The flat part is what a mean is taken over; the hairlines prove a blur
// happened - they survive unblurred and vanish blurred (T3's rowvar), and they
// are what ringcheck reads in the ring to prove the field is mine.
@interface R2QAFieldView : NSView { @public CGFloat level; }
@end
@implementation R2QAFieldView
- (BOOL)isOpaque { return YES; }
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    const NSRect b = self.bounds;
    [[NSColor colorWithSRGBRed:level green:level blue:level alpha:1.0] setFill];
    NSRectFill(b);
    [[NSColor colorWithSRGBRed:0 green:0 blue:0 alpha:1.0] setFill];
    for (CGFloat y = NSMinY(b); y < NSMaxY(b); y += 8) {
        NSRectFill(NSMakeRect(NSMinX(b), y, b.size.width, 1));
    }
}
@end

// ------------------------------------------------------- the product replicas

#if R2QA_SDK_26
// PltGlassView replica: Regular, no contentView, hitTest nil, autoresizing on,
// and the macOS 27 cornerConfiguration override verbatim from
// ext/plt/platform_cocoa.mm:524-527 (containerConcentric with a floor).
API_AVAILABLE(macos(26.0))
@interface R2QAGlassBackdrop : NSGlassEffectView { @public CGFloat concentricFloor; }
@end
@implementation R2QAGlassBackdrop
- (NSView*)hitTest:(NSPoint)p { (void)p; return nil; }
#if R2QA_SDK_27
- (NSViewCornerConfiguration*)cornerConfiguration API_AVAILABLE(macos(27.0)) {
    return [NSViewCornerConfiguration configurationWithRadius:
        [NSViewCornerRadius containerConcentricRadiusWithMinimum:concentricFloor]];
}
#endif
@end
#endif

// The frosted branch, ext/plt/platform_cocoa.mm:1434-1445. state is the whole
// difference between the product (Active) and the positive control (Follows).
@interface R2QABlurBackdrop : NSVisualEffectView
@end
@implementation R2QABlurBackdrop
- (NSView*)hitTest:(NSPoint)p { (void)p; return nil; }
@end

#if R2QA_SDK_27
// TerminalGlassStripView replica, lib/shitty/ui_csd_tabs.mm:83-90: concentric
// along the top only, square along the bottom, floor zero.
API_AVAILABLE(macos(27.0))
@interface R2QAGlassStrip : NSGlassEffectView
@end
@implementation R2QAGlassStrip
- (NSView*)hitTest:(NSPoint)p { (void)p; return nil; }
- (NSViewCornerConfiguration*)cornerConfiguration {
    NSViewCornerRadius* const square = [NSViewCornerRadius fixedRadius:0];
    return [NSViewCornerConfiguration configurationWithUniformTopRadius:
                [NSViewCornerRadius containerConcentricRadiusWithMinimum:0]
                                                      bottomLeftRadius:square
                                                     bottomRightRadius:square];
}
@end
#endif

// The terminal stand-in: a translucent flat fill (what -backgroundOpacity 30
// leaves over the glass) plus opaque white "text" bars that must stay sharp.
// Flipped so regions read top-left, like measure.py.
@interface R2QATerminal : NSView { @public CGFloat alpha; }
@end
@implementation R2QATerminal
- (BOOL)isFlipped { return YES; }
- (BOOL)isOpaque { return NO; }
- (NSView*)hitTest:(NSPoint)p { (void)p; return nil; }
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    [[NSColor colorWithSRGBRed:0.07 green:0.08 blue:0.11 alpha:alpha] setFill];
    NSRectFill(self.bounds);
    [[NSColor colorWithSRGBRed:0.95 green:0.96 blue:0.97 alpha:1.0] setFill];
    NSRectFill(NSMakeRect(40, 100, 240, 12));
    NSRectFill(NSMakeRect(40, 140, 300, 12));
    NSRectFill(NSMakeRect(40, 180, 180, 12));
}
@end

@interface R2QARoot : NSView
@end
@implementation R2QARoot
- (BOOL)isOpaque { return NO; }
@end

// A plain fill behind the title bar buttons, the TerminalTitlebarFillView
// stand-in: the strip's glass lives inside it, and T9 measured that this fill
// hands the window's shape down to a concentric child.
@interface R2QATitlebarFill : NSView
@end
@implementation R2QATitlebarFill
- (NSView*)hitTest:(NSPoint)p { (void)p; return nil; }
- (BOOL)isOpaque { return NO; }
@end

// ------------------------------------------------------- focus-loss witnesses

@interface R2QAWitness : NSObject {
@public
    int didResignKey, didBecomeKey, didResignActive, didBecomeActive;
}
@end
@implementation R2QAWitness
- (void)resignKey:(NSNotification*)n { (void)n; didResignKey += 1; fprintf(gLog, "WITNESS windowDidResignKey #%d\n", didResignKey); }
- (void)becomeKey:(NSNotification*)n { (void)n; didBecomeKey += 1; fprintf(gLog, "WITNESS windowDidBecomeKey #%d\n", didBecomeKey); }
- (void)resignActive:(NSNotification*)n { (void)n; didResignActive += 1; fprintf(gLog, "WITNESS appDidResignActive #%d\n", didResignActive); }
- (void)becomeActive:(NSNotification*)n { (void)n; didBecomeActive += 1; fprintf(gLog, "WITNESS appDidBecomeActive #%d\n", didBecomeActive); }
@end

// --------------------------------------------------------- stack and shots

static BOOL r2WindowRect(CGWindowID wid, CGRect* out) {
    const CGWindowID ids[1] = { wid };
    CFArrayRef const arr = CFArrayCreate(NULL, (const void**)ids, 1, NULL);
    CFArrayRef const info = CGWindowListCreateDescriptionFromArray(arr);
    CFRelease(arr);
    if (info == NULL) { return NO; }
    BOOL ok = NO;
    if (CFArrayGetCount(info) == 1) {
        CFDictionaryRef const d = (CFDictionaryRef)CFArrayGetValueAtIndex(info, 0);
        CFDictionaryRef const b = (CFDictionaryRef)CFDictionaryGetValue(d, kCGWindowBounds);
        if (b != NULL && CGRectMakeWithDictionaryRepresentation(b, out)) { ok = YES; }
    }
    CFRelease(info);
    return ok;
}

// Walks the on-screen stack front to back and refuses the shot if anything
// that is not mine sits above my backdrop and touches the capture rect. The
// decoy windows (this app's, and the decoy app's) are placed OUTSIDE the rect,
// so they read "misses-rect"; if one ever lands in the rect it is refused like
// any foreign window - glass samples what is behind, so a window of mine in
// the rect would still corrupt the frame (T4).
static BOOL r2StackIsClean(CGWindowID mine, CGWindowID backdrop, CGRect capture) {
    CFArrayRef const list = CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID);
    if (list == NULL) { fprintf(gLog, "STACK: no list\n"); return NO; }
    const CFIndex n = CFArrayGetCount(list);
    BOOL seenBackdrop = NO, clean = YES;
    int foreign = 0;
    fprintf(gLog, "STACK: %ld on-screen windows, front to back; capture %.0fx%.0f@%.0f,%.0f\n",
            (long)n, capture.size.width, capture.size.height, capture.origin.x, capture.origin.y);
    for (CFIndex i = 0; i < n; i += 1) {
        CFDictionaryRef const d = (CFDictionaryRef)CFArrayGetValueAtIndex(list, i);
        CFNumberRef const num = (CFNumberRef)CFDictionaryGetValue(d, kCGWindowNumber);
        int wid = 0; if (num != NULL) { CFNumberGetValue(num, kCFNumberIntType, &wid); }
        CFStringRef const owner = (CFStringRef)CFDictionaryGetValue(d, kCGWindowOwnerName);
        CFStringRef const name = (CFStringRef)CFDictionaryGetValue(d, kCGWindowName);
        CFDictionaryRef const bd = (CFDictionaryRef)CFDictionaryGetValue(d, kCGWindowBounds);
        CGRect r = CGRectZero; if (bd != NULL) { CGRectMakeWithDictionaryRepresentation(bd, &r); }
        const BOOL hits = CGRectIntersectsRect(r, capture);
        const char* ownerc = owner == NULL ? "?" : [(__bridge NSString*)owner UTF8String];
        const char* namec = name == NULL ? "" : [(__bridge NSString*)name UTF8String];
        const BOOL isMine = (wid == (int)mine) || (wid == (int)backdrop);
        const BOOL isCursor = owner != NULL && [(__bridge NSString*)owner isEqualToString:@"Window Server"]
                              && name != NULL && [(__bridge NSString*)name isEqualToString:@"Cursor"];
        const char* verdict = "below-backdrop";
        if (!seenBackdrop) {
            if (isMine) { verdict = "MINE"; }
            else if (!hits) { verdict = "misses-rect"; }
            else if (isCursor) { verdict = "cursor(not-drawn)"; }
            else { verdict = "FOREIGN-IN-RECT"; clean = NO; foreign += 1; }
        }
        fprintf(gLog, "  [%2ld] wid=%-7d %-24.24s %-22.22s %5.0fx%-5.0f@%5.0f,%-5.0f  %s\n",
                (long)i, wid, ownerc, namec, r.size.width, r.size.height, r.origin.x, r.origin.y, verdict);
        if (wid == (int)backdrop) { seenBackdrop = YES; }
    }
    CFRelease(list);
    if (!seenBackdrop) { fprintf(gLog, "STACK: my own backdrop is not on screen\n"); clean = NO; }
    fprintf(gLog, "STACK: foreign-in-rect=%d -> %s\n", foreign, clean ? "SHOOT" : "REFUSE");
    return clean;
}

// A real AppKit pump, not -[NSRunLoop runUntilDate:] (T9: the run loop alone
// leaves posted events and notifications sitting in the queue).
static void r2Settle(double seconds) {
    NSDate* const until = [NSDate dateWithTimeIntervalSinceNow:seconds];
    for (;;) {
        NSEvent* const e = [NSApp nextEventMatchingMask:NSEventMaskAny untilDate:until
                                               inMode:NSDefaultRunLoopMode dequeue:YES];
        if (e == nil) { break; }
        [NSApp sendEvent:e];
    }
}

typedef struct {
    NSWindow* backWin;
    NSWindow* probeWin;
    const char* outdir;
    int shots, refused;
} R2Ctx;

static BOOL r2Shoot(R2Ctx* ctx, const char* name) {
    r2Settle(0.30);
    CGRect wr;
    if (!r2WindowRect((CGWindowID)[ctx->probeWin windowNumber], &wr)) {
        fprintf(gLog, "SHOT %s: no rect from the window server\n", name);
        ctx->refused += 1; return NO;
    }
    // Grow by the ring, but never past the screen edge (screencapture -R clips
    // silently). The probe is centred with room, so this is a guard, not a fix.
    NSScreen* const screen = [NSScreen screens][0];
    const NSRect sf = screen.frame;
    CGRect cap = CGRectMake(wr.origin.x - kRing, wr.origin.y - kRing,
                            wr.size.width + 2 * kRing, wr.size.height + 2 * kRing);
    if (cap.origin.x < 0) { cap.size.width += cap.origin.x; cap.origin.x = 0; }
    if (cap.origin.y < 0) { cap.size.height += cap.origin.y; cap.origin.y = 0; }
    if (CGRectGetMaxX(cap) > sf.size.width) { cap.size.width = sf.size.width - cap.origin.x; }
    if (CGRectGetMaxY(cap) > sf.size.height) { cap.size.height = sf.size.height - cap.origin.y; }
    fprintf(gLog, "SHOT %s: key=%d active=%d main=%d\n", name,
            (int)[ctx->probeWin isKeyWindow], (int)[NSApp isActive], (int)[ctx->probeWin isMainWindow]);
    if (!r2StackIsClean((CGWindowID)[ctx->probeWin windowNumber],
                        (CGWindowID)[ctx->backWin windowNumber], cap)) {
        fprintf(gLog, "SHOT %s: REFUSED, no file written\n", name);
        ctx->refused += 1; return NO;
    }
    NSString* const path = [NSString stringWithFormat:@"%s/%s.png", ctx->outdir, name];
    NSTask* const t = [[NSTask alloc] init];
    t.launchPath = @"/usr/sbin/screencapture";
    t.arguments = @[@"-x", @"-o", @"-t", @"png",
                    [NSString stringWithFormat:@"-R%.0f,%.0f,%.0f,%.0f", cap.origin.x, cap.origin.y, cap.size.width, cap.size.height],
                    path];
    [t launch]; [t waitUntilExit];
    const int rc = t.terminationStatus;
    fprintf(gLog, "SHOT %s: rc=%d requested %.0fx%.0f at %.0f,%.0f -> %s\n",
            name, rc, cap.size.width, cap.size.height, cap.origin.x, cap.origin.y, [path UTF8String]);
    // capture rect, window rect, scale - ringcheck and measure.py read these.
    NSString* const side = [NSString stringWithFormat:@"%s/%s.rect", ctx->outdir, name];
    [[NSString stringWithFormat:@"%.0f %.0f %.0f %.0f %.0f %.0f %.0f %.0f %.2f\n",
      cap.origin.x, cap.origin.y, cap.size.width, cap.size.height,
      wr.origin.x, wr.origin.y, wr.size.width, wr.size.height,
      ctx->probeWin.backingScaleFactor] writeToFile:side atomically:YES encoding:NSUTF8StringEncoding error:NULL];
    ctx->shots += 1;
    return rc == 0;
}

static void r2Move(CGPoint p) {
    CGEventRef const e = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, p, kCGMouseButtonLeft);
    CGEventPost(kCGHIDEventTap, e); CFRelease(e);
}

// ------------------------------------------------------------------- helpers

static const char* argStr(int argc, const char** argv, const char* key, const char* fallback) {
    for (int i = 1; i + 1 < argc; i += 1) { if (strcmp(argv[i], key) == 0) { return argv[i + 1]; } }
    return fallback;
}
static double argNum(int argc, const char** argv, const char* key, double fallback) {
    const char* const s = argStr(argc, argv, key, NULL);
    return s == NULL ? fallback : atof(s);
}

static NSWindow* r2MakeBackdrop(NSScreen* screen, CGFloat field) {
    const NSRect sf = screen.frame;
    NSWindow* const w = [[NSWindow alloc] initWithContentRect:sf styleMask:NSWindowStyleMaskBorderless
                                                      backing:NSBackingStoreBuffered defer:NO];
    w.opaque = YES; w.hasShadow = NO; w.level = NSNormalWindowLevel;
    w.ignoresMouseEvents = YES;
    w.collectionBehavior = NSWindowCollectionBehaviorStationary | NSWindowCollectionBehaviorIgnoresCycle;
    R2QAFieldView* const v = [[R2QAFieldView alloc] initWithFrame:NSMakeRect(0, 0, sf.size.width, sf.size.height)];
    v->level = field;
    v.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    w.contentView = v;
    [w setFrame:sf display:YES];
    [w orderFrontRegardless];
    return w;
}

// The backdrop under test, added the way the product adds it: a sibling below
// the content view, inside the frame view. For the borderless probe the root
// IS the content view, so the backdrop goes below it in the root's superview
// (the window's frame view), exactly platform_cocoa.mm:1450.
static NSView* r2MakeBackdropView(NSWindow* win, NSView* root, const char* kind) {
    NSView* const frameView = root.superview != nil ? root.superview : root;
    NSView* const content = root;
    NSView* backdrop = nil;
    if (strcmp(kind, "glass") == 0) {
#if R2QA_SDK_26
        if (@available(macOS 26.0, *)) {
            R2QAGlassBackdrop* const g = [[R2QAGlassBackdrop alloc] initWithFrame:frameView.bounds];
            g.style = NSGlassEffectViewStyleRegular;
            g.translatesAutoresizingMaskIntoConstraints = YES;
            g.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
            g.cornerRadius = kWindowRadius;
            g->concentricFloor = kWindowRadius;
            backdrop = g;
        }
#endif
    } else {
        R2QABlurBackdrop* const f = [[R2QABlurBackdrop alloc] initWithFrame:frameView.bounds];
        f.material = NSVisualEffectMaterialUnderWindowBackground;
        f.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        f.state = (strcmp(kind, "blur-follows") == 0) ? NSVisualEffectStateFollowsWindowActiveState
                                                       : NSVisualEffectStateActive;
        f.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        backdrop = f;
    }
    if (backdrop != nil) { [frameView addSubview:backdrop positioned:NSWindowBelow relativeTo:content]; }
    return backdrop;
}

static void r2PrintRadii(const char* label, NSView* v) {
    NSViewCornerRadii* const r = v.effectiveCornerRadii;
    fprintf(gLog, "RADII %-34s size=%.0fx%.0f effective=%s\n", label,
            v.frame.size.width, v.frame.size.height,
            r == nil ? "nil" : [[NSString stringWithFormat:@"tl=%.2f tr=%.2f bl=%.2f br=%.2f",
                                 r.topLeft, r.topRight, r.bottomLeft, r.bottomRight] UTF8String]);
}

// ------------------------------------------------------------------- scenes

static int sceneFocus(int argc, const char** argv, const char* outdir, const char* tag,
                      const char* kind, double field) {
    NSScreen* const screen = [NSScreen screens][0];
    const NSRect sf = screen.frame;
    NSWindow* const backWin = r2MakeBackdrop(screen, field);

    const NSRect pf = NSMakeRect(NSMidX(sf) - kProbeW / 2, NSMidY(sf) - kProbeH / 2, kProbeW, kProbeH);
    R2QAWindow* const probeWin = [[R2QAWindow alloc] initWithContentRect:pf styleMask:NSWindowStyleMaskBorderless
                                                                 backing:NSBackingStoreBuffered defer:NO];
    probeWin.opaque = NO; probeWin.backgroundColor = [NSColor clearColor];
    probeWin.hasShadow = NO; probeWin.level = NSNormalWindowLevel;
    probeWin.acceptsMouseMovedEvents = YES;
    R2QARoot* const root = [[R2QARoot alloc] initWithFrame:NSMakeRect(0, 0, kProbeW, kProbeH)];
    probeWin.contentView = root;

    R2QAWitness* const wit = [[R2QAWitness alloc] init];
    [probeWin setDelegate:(id)wit];
    [[NSNotificationCenter defaultCenter] addObserver:wit selector:@selector(resignKey:)
                                                 name:NSWindowDidResignKeyNotification object:probeWin];
    [[NSNotificationCenter defaultCenter] addObserver:wit selector:@selector(becomeKey:)
                                                 name:NSWindowDidBecomeKeyNotification object:probeWin];
    [[NSNotificationCenter defaultCenter] addObserver:wit selector:@selector(resignActive:)
                                                 name:NSApplicationDidResignActiveNotification object:NSApp];
    [[NSNotificationCenter defaultCenter] addObserver:wit selector:@selector(becomeActive:)
                                                 name:NSApplicationDidBecomeActiveNotification object:NSApp];

    NSView* const backdrop = r2MakeBackdropView(probeWin, root, kind);
    R2QATerminal* const term = [[R2QATerminal alloc] initWithFrame:root.bounds];
    term->alpha = 0.30;
    term.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [root addSubview:term];

    R2Ctx ctx = { backWin, probeWin, outdir, 0, 0 };
    fprintf(gLog, "FOCUS kind=%s field=%.2f backdrop=%s\n", kind, field,
            backdrop == nil ? "NIL" : [[backdrop className] UTF8String]);

    [probeWin makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    r2Settle(0.9);
    // Park the pointer off the window so no hover response rides along.
    r2Move(CGPointMake(NSMinX(pf) - 90, sf.size.height - (NSMinY(pf) - 90)));
    r2Settle(0.3);
    char nm[256];
    snprintf(nm, sizeof nm, "%s-1-focused", tag); r2Shoot(&ctx, nm);

    // ---- level 1: window resigns key, app stays active. A decoy window of
    // THIS app, bottom-left, far outside the capture rect, takes key.
    const NSRect df = NSMakeRect(8, 8, 220, 140);
    R2QAWindow* const decoy = [[R2QAWindow alloc] initWithContentRect:df styleMask:NSWindowStyleMaskBorderless
                                                              backing:NSBackingStoreBuffered defer:NO];
    decoy.opaque = YES; decoy.backgroundColor = [NSColor colorWithSRGBRed:0.5 green:0.2 blue:0.2 alpha:1.0];
    decoy.hasShadow = NO; decoy.level = NSNormalWindowLevel;
    [decoy makeKeyAndOrderFront:nil];
    r2Settle(0.05);
    for (int i = 0; i < 6; i += 1) {
        snprintf(nm, sizeof nm, "%s-2-unkey-b%d", tag, i); r2Shoot(&ctx, nm);
        r2Settle(0.22);
    }
    r2Settle(0.4);
    snprintf(nm, sizeof nm, "%s-3-unkey", tag); r2Shoot(&ctx, nm);
    fprintf(gLog, "LEVEL1 key=%d active=%d resignKey=%d resignActive=%d\n",
            (int)[probeWin isKeyWindow], (int)[NSApp isActive], wit->didResignKey, wit->didResignActive);
    [decoy orderOut:nil];

    // ---- level 2: app resigns active. A SECOND instance of this binary
    // activates itself with a window top-left, outside the rect. Everything
    // on screen stays mine; the stack gate still refuses any rect intruder.
    NSString* const exe = [[NSBundle mainBundle] executablePath];
    NSString* const readyPath = [NSString stringWithFormat:@"%s/%s.decoy-ready", outdir, tag];
    [[NSFileManager defaultManager] removeItemAtPath:readyPath error:NULL];
    NSTask* const decoyApp = [[NSTask alloc] init];
    decoyApp.launchPath = exe;
    decoyApp.arguments = @[@"--scene", @"decoyapp", @"--out", [NSString stringWithUTF8String:outdir],
                           @"--tag", [NSString stringWithUTF8String:tag]];
    [decoyApp launch];
    // Pump while waiting so the resignActive notification is delivered.
    BOOL ready = NO;
    for (int i = 0; i < 60 && !ready; i += 1) {
        r2Settle(0.1);
        ready = [[NSFileManager defaultManager] fileExistsAtPath:readyPath];
    }
    fprintf(gLog, "DECOY ready=%d active=%d key=%d resignActive=%d\n",
            (int)ready, (int)[NSApp isActive], (int)[probeWin isKeyWindow], wit->didResignActive);
    r2Settle(0.3);
    for (int i = 0; i < 6; i += 1) {
        snprintf(nm, sizeof nm, "%s-4-inactive-b%d", tag, i); r2Shoot(&ctx, nm);
        r2Settle(0.22);
    }
    r2Settle(0.4);
    snprintf(nm, sizeof nm, "%s-5-inactive", tag); r2Shoot(&ctx, nm);

    // ---- refocus: kill the decoy app, take key back.
    [decoyApp terminate]; [decoyApp waitUntilExit];
    [probeWin makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    r2Settle(0.7);
    snprintf(nm, sizeof nm, "%s-6-refocused", tag); r2Shoot(&ctx, nm);
    fprintf(gLog, "REFOCUS key=%d active=%d becomeKey=%d becomeActive=%d\n",
            (int)[probeWin isKeyWindow], (int)[NSApp isActive], wit->didBecomeKey, wit->didBecomeActive);

    fprintf(gLog, "DONE shots=%d refused=%d\n", ctx.shots, ctx.refused);
    fflush(gLog);
    [probeWin orderOut:nil]; [backWin orderOut:nil];
    return ctx.refused == 0 ? 0 : 2;
}

static int sceneCorners(int argc, const char** argv, const char* outdir, const char* tag, double field) {
    NSScreen* const screen = [NSScreen screens][0];
    const NSRect sf = screen.frame;
    NSWindow* const backWin = r2MakeBackdrop(screen, field);
    const NSRect pf = NSMakeRect(NSMidX(sf) - kProbeW / 2, NSMidY(sf) - kProbeH / 2, kProbeW, kProbeH);
    const int titled = (int)argNum(argc, argv, "--titled", 1);
    R2Ctx ctx = { backWin, nil, outdir, 0, 0 };

    NSWindowStyleMask mask = titled ? (NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                       NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable)
                                    : (NSWindowStyleMaskBorderless | NSWindowStyleMaskResizable);
    R2QAWindow* const win = [[R2QAWindow alloc] initWithContentRect:pf styleMask:mask
                                                          backing:NSBackingStoreBuffered defer:NO];
    win.opaque = NO; win.backgroundColor = [NSColor clearColor]; win.hasShadow = NO;
    win.level = NSNormalWindowLevel;
    if (titled) { win.titlebarAppearsTransparent = YES; win.titleVisibility = NSWindowTitleHidden; }
    R2QARoot* const root = [[R2QARoot alloc] initWithFrame:NSMakeRect(0, 0, kProbeW, kProbeH)];
    win.contentView = root;
    ctx.probeWin = win;

    NSView* const backdrop = r2MakeBackdropView(win, root, "glass");
    R2QATerminal* const term = [[R2QATerminal alloc] initWithFrame:root.bounds];
    term->alpha = 0.30; term.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [root addSubview:term];

    // The title bar strip replica, parented the product's way: fill behind the
    // standard buttons in the title bar container (found via the zoom button),
    // glass sheet inside the fill.
    NSView* strip = nil;
    if (titled) {
        NSButton* const zoom = [win standardWindowButton:NSWindowZoomButton];
        NSView* const titlebar = zoom != nil ? zoom.superview : nil;
        if (titlebar != nil) {
            R2QATitlebarFill* const fill = [[R2QATitlebarFill alloc] initWithFrame:titlebar.bounds];
            fill.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
            [titlebar addSubview:fill positioned:NSWindowBelow relativeTo:nil];
#if R2QA_SDK_27
            if (@available(macOS 27.0, *)) {
                R2QAGlassStrip* const s = [[R2QAGlassStrip alloc] initWithFrame:fill.bounds];
                s.style = NSGlassEffectViewStyleClear;
                s.cornerRadius = 0;
                s.translatesAutoresizingMaskIntoConstraints = YES;
                s.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
                [fill addSubview:s];
                strip = s;
            }
#endif
        }
    }

    [win makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    r2Settle(0.9);
    fprintf(gLog, "CORNERS titled=%d field=%.2f\n", titled, field);
    if (backdrop != nil) { r2PrintRadii(titled ? "backdrop concentric(floor12) titled" : "backdrop concentric(floor12) borderless", backdrop); }
    if (strip != nil) { r2PrintRadii("strip concentric-top/square-bottom", strip); }
    char nm[256];
    snprintf(nm, sizeof nm, "%s-%s", tag, titled ? "titled" : "borderless");
    r2Shoot(&ctx, nm);

#if R2QA_SDK_27
    // З-1 live: the two R2-test survivors, reproduced where they are visible.
    // In a BORDERLESS window the frame declares no shape, so the floor is the
    // whole answer - floor->0.0 squares the corners (P10), and a dropped
    // invalidate leaves the cached radius stale after a change (P11). In a
    // TITLED window the container's 16 wins and floor->0.0 is invisible.
    if (@available(macOS 27.0, *)) {
        R2QAGlassBackdrop* const g = (R2QAGlassBackdrop*)backdrop;
        if (g != nil) {
            fprintf(gLog, "MUT live floor demo (titled=%d)\n", titled);
            r2PrintRadii("floor=12 baseline", g);
            g->concentricFloor = 0.0;                 // P10: floor -> 0.0
            r2Settle(0.3);
            r2PrintRadii("floor=0 NO invalidate (cached?)", g);
            [g invalidateCornerConfiguration];
            r2Settle(0.3);
            r2PrintRadii("floor=0 WITH invalidate", g);
            g->concentricFloor = 20.0;                // a radius change
            r2Settle(0.3);
            r2PrintRadii("floor=20 NO invalidate (P11 stale?)", g);
            [g invalidateCornerConfiguration];        // P11 restored
            r2Settle(0.3);
            r2PrintRadii("floor=20 WITH invalidate", g);
            g->concentricFloor = kWindowRadius;
            [g invalidateCornerConfiguration];
            r2Settle(0.3);
            r2PrintRadii("floor=12 restored", g);
        }
    }
#endif
    fprintf(gLog, "DONE shots=%d refused=%d\n", ctx.shots, ctx.refused);
    fflush(gLog);
    [win orderOut:nil]; [backWin orderOut:nil];
    return ctx.refused == 0 ? 0 : 2;
}

static int sceneDecoyApp(int argc, const char** argv, const char* outdir, const char* tag) {
    (void)argc; (void)argv;
    NSScreen* const screen = [NSScreen screens][0];
    const NSRect sf = screen.frame;
    // Top-left, far outside the centred probe's capture rect.
    const NSRect df = NSMakeRect(8, sf.size.height - 148, 220, 140);
    R2QAWindow* const w = [[R2QAWindow alloc] initWithContentRect:df styleMask:NSWindowStyleMaskBorderless
                                                          backing:NSBackingStoreBuffered defer:NO];
    w.opaque = YES; w.backgroundColor = [NSColor colorWithSRGBRed:0.2 green:0.4 blue:0.6 alpha:1.0];
    w.hasShadow = NO; w.level = NSNormalWindowLevel;
    [w makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    r2Settle(0.6);
    NSString* const readyPath = [NSString stringWithFormat:@"%s/%s.decoy-ready", outdir, tag];
    [[NSString stringWithFormat:@"active=%d key=%d\n", (int)[NSApp isActive], (int)[w isKeyWindow]]
        writeToFile:readyPath atomically:YES encoding:NSUTF8StringEncoding error:NULL];
    fprintf(gLog, "DECOYAPP up active=%d key=%d, waiting for SIGTERM\n", (int)[NSApp isActive], (int)[w isKeyWindow]);
    fflush(gLog);
    for (;;) { r2Settle(0.5); }   // terminated by the parent
    return 0;
}

int main(int argc, const char** argv) {
    @autoreleasepool {
        const char* const outdir = argStr(argc, argv, "--out", ".");
        const char* const scene = argStr(argc, argv, "--scene", "focus");
        const char* const tag = argStr(argc, argv, "--tag", "frame");
        const char* const kind = argStr(argc, argv, "--backdrop", "glass");
        const double field = argNum(argc, argv, "--field", 0.10);

        // The decoy app is a second process with the same tag; give it its own
        // log so it cannot truncate the parent's (two writers, one file).
        const char* const logTag = (strcmp(scene, "decoyapp") == 0)
            ? [[NSString stringWithFormat:@"%s-decoyapp", tag] UTF8String] : tag;
        NSString* const logPath = [NSString stringWithFormat:@"%s/%s.log", outdir, logTag];
        gLog = fopen([logPath UTF8String], "w");
        if (gLog == NULL) { gLog = stderr; }
        setvbuf(gLog, NULL, _IOLBF, 0);
        fprintf(gLog, "R2QA probe scene=%s tag=%s kind=%s field=%.2f SDK26=%d SDK27=%d\n",
                scene, tag, kind, field, R2QA_SDK_26, R2QA_SDK_27);

        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];

        int rc;
        if (strcmp(scene, "focus") == 0) { rc = sceneFocus(argc, argv, outdir, tag, kind, field); }
        else if (strcmp(scene, "corners") == 0) { rc = sceneCorners(argc, argv, outdir, tag, field); }
        else if (strcmp(scene, "decoyapp") == 0) { rc = sceneDecoyApp(argc, argv, outdir, tag); }
        else { fprintf(gLog, "unknown scene %s\n", scene); rc = 3; }
        fflush(gLog);
        if (gLog != stderr) { fclose(gLog); }
        return rc;
    }
}
