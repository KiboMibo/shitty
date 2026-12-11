// R3-qa probe: the visual half of wave 3 that R3-test handed over, on the
// CURRENT master (dd211a83), including the late layered-window revision.
//
//   scene pill     - the non-layered glass path, where the pill exists
//                    (+layeredWindow in the product; layeredWindow is NoArg
//                    with hardDefault "true", options.cpp:128, so "+" is the
//                    off form). Replica of ui_sidebar_tabs.mm as it stands:
//                    window backdrop Regular (PltGlassView), frame clear
//                    bg@0.60 (backgroundOpacity 60 -> alpha 153/255), the
//                    panel's flat tone fg@0.04 OVER the pill (T10, fade gone
//                    since 92dbc62d), no seam under glass, and the pill:
//                    NSGlassEffectView Clear, cornerRadius 6, tintColor
//                    bg@sidebarTabTint/100, parented inside the content view
//                    BELOW the panel (applyPill, :1141-1251).
//                    --tint 0/65/100 walks the scale ends R4-qa left to the
//                    human; --pill 0 is the control without the element.
//
//   scene seam     - the sidebar/grid boundary on all three backdrops.
//                    glass: tone, no line (T10). blur/off: the thinnest coat
//                    (tint_coat.h, ported below) plus separator shade(0.30)
//                    and the 1 px line at x=219 (:2083, :2208-2211).
//                    --seam 0 is the control without the line; --tone 0 the
//                    control without the tone. Measurements are differential
//                    against these controls (CLAUDE.md: a striped backdrop
//                    spoils rectangle reads; the first table row is zero).
//
//   scene titlebar - the second unprotected colour line (ui_csd_tabs.mm
//                    applyTitlebarColor, :568-618): under glass the flat tint
//                    bg@windowTintAlpha stands down for a Clear sheet
//                    (TerminalGlassStripView: concentric top, square bottom);
//                    under blur the flat tint paints. R3-test had no headless
//                    observer for it - the numbers here are the QA's.
//
//   scene layered  - the layered window (92dbc62d, the default path): the
//                    surface mix(bg,fg,0.06)@0.55 with the panel hole,
//                    shadow and hairline (applyLayers, :1328-1448), an
//                    untinted Regular sheet the panel's size, the metal
//                    clipped to the rounded panel, flat selection fg@0.16
//                    radius 10 (:2451-2469), no tone, no seam, NO pill
//                    (asserted from the live tree), title bar fill clear.
//
// Capture discipline follows CLAUDE.md, paid for by T3/T4/T6/T7 and copied
// from the accepted R2-qa probe (qa/R2-liquid-glass):
//   - the backdrop is MY OWN full-screen opaque window at level 0, directly
//     below the probe window (level -1 does not composite through glass);
//   - the capture rect is the probe window's rect AS THE WINDOW SERVER
//     REPORTS IT, re-read before every shot, never cached (T6), grown by a
//     40 pt ring of my own backdrop so ringcheck has a field to read;
//   - before every shot the whole on-screen window stack is walked, and if
//     anything that is not mine sits above my backdrop and intersects the
//     capture rect, THE SHOT IS NOT TAKEN. Mechanical, not advisory (T7);
//   - screencapture -R silently clips at the screen edge, so the requested
//     rect and the window rect are written next to every frame and checked.
//
// Nothing here is ever pointed at a product window. The product's own hover
// and cmd+b evidence is a separate -verbose stderr run (prodrun.sh), no
// pixels, done outside this probe so it cannot steal focus mid-measurement.
//
// Build: clang -fobjc-arc -Wall -framework AppKit -framework QuartzCore -o r3qaprobe r3qaprobe.m
// Run:   ./r3qaprobe --scene pill --field 0.10 --tint 65 --pill 1 --tone 1 --out out --tag p65-dark

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#if defined(MAC_OS_VERSION_26_0) && MAC_OS_X_VERSION_MAX_ALLOWED >= MAC_OS_VERSION_26_0
#define R3QA_SDK_26 1
#else
#define R3QA_SDK_26 0
#endif
#if defined(MAC_OS_VERSION_27_0) && MAC_OS_X_VERSION_MAX_ALLOWED >= MAC_OS_VERSION_27_0
#define R3QA_SDK_27 1
#else
#define R3QA_SDK_27 0
#endif

static const CGFloat kProbeW = 900;
static const CGFloat kProbeH = 560;
static const CGFloat kRing = 40;
static const CGFloat kWindowRadius = 12;   // borderless floor, as R2-qa

// The product's default theme, Catppuccin Mocha (terminal_colors.json, the
// hardDefault colorScheme): bg #1e1e2e, fg #cdd6f4, cr unset -> fg
// (options.cpp:1602). backgroundOpacity 60 -> alpha 153/255 = 0.6
// (render_blend.h:37-39).
static const CGFloat kBg[3] = {30.0 / 255.0, 30.0 / 255.0, 46.0 / 255.0};
static const CGFloat kFg[3] = {205.0 / 255.0, 214.0 / 255.0, 244.0 / 255.0};
static const CGFloat kAlpha = 153.0 / 255.0;

// ui_sidebar_tabs.mm constants, named where the product names them.
static const CGFloat kSidebarW = 220;      // -sidebarWidth hardDefault
static const CGFloat kRowH = 36;           // SidebarMetrics::rowHeight
static const CGFloat kListTop = 6;         // SidebarMetrics::listTop
static const CGFloat kPillInset = 6;       // SidebarMetrics::pillInset
static const CGFloat kTextInset = 16;      // SidebarMetrics::textInset
static const CGFloat kGutter = 18;         // SidebarMetrics::numberGutter
static const CGFloat kPillRadius = 6;      // :560
static const CGFloat kTone = 0.04;         // sidebarGlassTone :596
static const CGFloat kPanelTint = 0.06;    // sidebarPanelTint :487
static const CGFloat kLayeredPillRadius = 10;  // :563
static const CGFloat kLayeredListTop = 40;     // :608
static const CGFloat kPanelGap = 8;        // -panelGap hardDefault
static const CGFloat kPanelRadius = 12;    // -panelRadius hardDefault
static const CGFloat kSidebarOpacity = 0.55;   // -sidebarOpacity hardDefault
static const CGFloat kTabOpacity = 0.16;       // -sidebarTabOpacity hardDefault

static FILE* gLog = NULL;

static NSColor* bgc(CGFloat a) { return [NSColor colorWithSRGBRed:kBg[0] green:kBg[1] blue:kBg[2] alpha:a]; }
static NSColor* fgc(CGFloat a) { return [NSColor colorWithSRGBRed:kFg[0] green:kFg[1] blue:kFg[2] alpha:a]; }
// sidebarMix / shade: opts->fg mixed into opts->bg (:511, :2078-2082,
// sidebarColor unset branch, literally as it stands).
static NSColor* shade(CGFloat f) { return [bgc(1.0) blendedColorWithFraction:f ofColor:fgc(1.0)]; }

// tint_coat.h thinnestCoat, ported line for line (the integer arithmetic is
// the contract; the panel's default colour is mixed by AppKit and read back
// through sRGB, exactly terminalColorFromNsColor :494-505).
typedef struct { u_int8_t r, g, b, a; } Coat;
static Coat thinnestCoat(u_int8_t tr, u_int8_t tg, u_int8_t tb, u_int8_t br, u_int8_t bg_, u_int8_t bb) {
    const u_int8_t target[3] = {tr, tg, tb};
    const u_int8_t backdrop[3] = {br, bg_, bb};
    u_int32_t alpha = 0;
    for (unsigned c = 0; c < 3; c += 1) {
        const u_int32_t headroom = target[c] >= backdrop[c] ? (u_int32_t)(255 - backdrop[c]) : (u_int32_t)backdrop[c];
        if (headroom == 0) { continue; }
        const u_int32_t distance = target[c] >= backdrop[c] ? (u_int32_t)(target[c] - backdrop[c]) : (u_int32_t)(backdrop[c] - target[c]);
        const u_int32_t needed = (distance * 255 + headroom - 1) / headroom;
        alpha = needed > alpha ? needed : alpha;
    }
    if (alpha == 0) { const Coat zero = {tr, tg, tb, 0}; return zero; }
    if (alpha > 255) { alpha = 255; }
    Coat out = {0, 0, 0, (u_int8_t)alpha};
    for (unsigned c = 0; c < 3; c += 1) {
        const u_int8_t base = backdrop[c];
        const u_int32_t distance = target[c] >= base ? (u_int32_t)(target[c] - base) : (u_int32_t)(base - target[c]);
        const u_int32_t moved = (distance * 255 + alpha / 2) / alpha;
        if (target[c] >= base) {
            const u_int32_t raised = (u_int32_t)base + moved;
            ((u_int8_t*)&out)[c] = (u_int8_t)(raised > 255 ? 255 : raised);
        } else {
            ((u_int8_t*)&out)[c] = (u_int8_t)(moved >= (u_int32_t)base ? 0 : (u_int32_t)base - moved);
        }
    }
    return out;
}

// ------------------------------------------------------------- my own windows

@interface R3QAWindow : NSWindow
@end
@implementation R3QAWindow
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return YES; }
@end

// The synthetic field: one flat colour plus a black hairline every 8 points.
// The hairlines prove a blur happened and are what ringcheck reads in the
// ring to prove the field is mine (R2-qa, T3).
@interface R3QAFieldView : NSView { @public CGFloat level; }
@end
@implementation R3QAFieldView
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

#if R3QA_SDK_26
// PltGlassView replica (ext/plt/platform_cocoa.mm:165-173, :494-527):
// Regular, no contentView, hitTest nil, concentric corner configuration with
// the window-radius floor on macOS 27.
API_AVAILABLE(macos(26.0))
@interface R3QAGlassBackdrop : NSGlassEffectView { @public CGFloat concentricFloor; }
@end
@implementation R3QAGlassBackdrop
- (NSView*)hitTest:(NSPoint)p { (void)p; return nil; }
#if R3QA_SDK_27
- (NSViewCornerConfiguration*)cornerConfiguration API_AVAILABLE(macos(27.0)) {
    return [NSViewCornerConfiguration configurationWithRadius:
        [NSViewCornerRadius containerConcentricRadiusWithMinimum:concentricFloor]];
}
#endif
@end
#endif

// PltBackdropView replica: the frosted branch, held Active like the product.
@interface R3QABlurBackdrop : NSVisualEffectView
@end
@implementation R3QABlurBackdrop
- (NSView*)hitTest:(NSPoint)p { (void)p; return nil; }
@end

#if R3QA_SDK_27
// TerminalGlassStripView replica, ui_csd_tabs.mm:83-90 verbatim: concentric
// along the top only, square along the bottom, floor zero.
API_AVAILABLE(macos(27.0))
@interface R3QAGlassStrip : NSGlassEffectView
@end
@implementation R3QAGlassStrip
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

// The CAMetalLayer stand-in: the frame clear, opts->bg at the terminal's own
// alpha over the whole window (the renderer clears the chrome reserve strip
// too), plus opaque fg "text" bars in the grid region that must stay sharp.
// Flipped so regions read top-left, like measure.py.
@interface R3QAMetal : NSView { @public BOOL bars; }
@end
@implementation R3QAMetal
- (BOOL)isFlipped { return YES; }
- (BOOL)isOpaque { return NO; }
- (NSView*)hitTest:(NSPoint)p { (void)p; return nil; }
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    [bgc(kAlpha) setFill];
    NSRectFill(self.bounds);
    if (bars) {
        [fgc(1.0) setFill];
        NSRectFill(NSMakeRect(260, 460, 300, 12));
        NSRectFill(NSMakeRect(260, 486, 220, 12));
        NSRectFill(NSMakeRect(260, 512, 340, 12));
    }
}
@end

// The sidebar panel replica (TerminalSidebarView drawRect:, the branches that
// matter here). Flipped, like the product's panel. Under glass: the flat tone
// fg@0.04 and NO seam; the active row's fill is the floating pill parented
// below this view, so nothing is painted for it here (:2470-2477). Under
// blur/off: the thinnest coat over the frame clear, separator shade(0.30),
// the 1 px line, activeFill shade(0.20) for the active row. Rows carry the
// product's own type: active title semibold smallSystemFontSize in fg, idle
// titles shade(0.62), sublines shade(0.42) a point smaller, the number
// gutter, and the cursor-coloured bar at the leading edge (cr = fg unset).
@interface R3QAPanel : NSView {
@public
    BOOL glass;       // the glassSurface branch
    BOOL tone;        // paint fg@0.04 (glass branch only)
    BOOL seam;        // paint the 1 px separator (blur/off branch only)
    BOOL layered;     // the layered surface: no background paint at all,
                      // flat selection fg@0.16 radius 10, hover half of it
    BOOL coat;        // blur/off: paint the thinnest coat
    NSInteger active; // which row is active
    NSInteger hover;  // which row is hovered (-1 none)
    CGFloat listTop;  // 6 non-layered, 40 layered
}
@end
@implementation R3QAPanel
- (BOOL)isFlipped { return YES; }
- (BOOL)isOpaque { return NO; }
- (NSView*)hitTest:(NSPoint)p { (void)p; return nil; }
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    const NSRect b = self.bounds;
    if (layered) {
        // Nothing: the surface underneath is the panel (:2171-2172).
    } else if (glass) {
        if (tone) {
            [fgc(kTone) setFill];
            NSRectFillUsingOperation(b, NSCompositingOperationSourceOver);
        }
    } else {
        if (coat) {
            // The panel's default colour, mixed by AppKit and read back in
            // sRGB bytes, then the thinnest coat that lands it over bg.
            NSColor* const panel = shade(kPanelTint);
            NSColor* const srgb = [panel colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
            const u_int8_t pr = (u_int8_t)(srgb.redComponent * 255.0 + 0.5);
            const u_int8_t pg = (u_int8_t)(srgb.greenComponent * 255.0 + 0.5);
            const u_int8_t pb = (u_int8_t)(srgb.blueComponent * 255.0 + 0.5);
            const Coat c = thinnestCoat(pr, pg, pb, 30, 30, 46);
            [[NSColor colorWithSRGBRed:c.r / 255.0 green:c.g / 255.0 blue:c.b / 255.0 alpha:c.a / 255.0] setFill];
            NSRectFillUsingOperation(b, NSCompositingOperationSourceOver);
        }
        if (seam) {
            [shade(0.30) setFill];
            NSRectFill(NSMakeRect(NSMaxX(b) - 1, NSMinY(b), 1, b.size.height));
        }
    }
    const CGFloat fontSize = [NSFont smallSystemFontSize];
    NSFont* const font = [NSFont systemFontOfSize:fontSize];
    NSFont* const activeFont = [NSFont systemFontOfSize:fontSize weight:NSFontWeightSemibold];
    NSFont* const subFont = [NSFont systemFontOfSize:fontSize - 1];
    NSDictionary* const activeAttrs = @{NSFontAttributeName: activeFont, NSForegroundColorAttributeName: fgc(1.0)};
    NSDictionary* const idleAttrs = @{NSFontAttributeName: font, NSForegroundColorAttributeName: shade(0.62)};
    NSDictionary* const subAttrs = @{NSFontAttributeName: subFont, NSForegroundColorAttributeName: shade(0.42)};
    NSDictionary* const numAttrs = @{NSFontAttributeName: font, NSForegroundColorAttributeName: shade(0.42)};
    NSArray<NSString*>* const titles = @[@"zsh", @"vim", @"top", @"ssh", @"git", @"man", @"less", @"tail", @"htop", @"node", @"make", @"find", @"grep", @"awk", @"sed"];
    NSArray<NSString*>* const subs = @[@"~", @"notes", @"cpu", @"host", @"log", @"ls", @"pipe", @"out", @"proc", @"js", @"all", @"dir", @"pat", @"txt", @"cfg"];
    for (NSInteger i = 0; i < (NSInteger)titles.count; i += 1) {
        const CGFloat top = listTop + kRowH * (CGFloat)i;
        if (top + kRowH > NSMaxY(b)) { break; }
        const NSRect row = NSMakeRect(NSMinX(b), top, b.size.width, kRowH);
        const NSRect pill = NSInsetRect(row, kPillInset, 1);
        const BOOL isActive = i == active;
        const BOOL isHovered = i == hover;
        if (layered) {
            if (isActive || isHovered) {
                const NSRect shape = NSInsetRect(pill, 0.5, 0.5);
                NSBezierPath* const path = [NSBezierPath bezierPathWithRoundedRect:shape xRadius:kLayeredPillRadius yRadius:kLayeredPillRadius];
                [fgc(isActive ? kTabOpacity : kTabOpacity / 2) setFill];
                [path fill];
                if (isActive) {
                    [fgc(0.10) setStroke];
                    path.lineWidth = 1;
                    [path stroke];
                }
            }
        } else if (!glass && (isActive || isHovered)) {
            [(isActive ? shade(0.20) : shade(0.12)) setFill];
            [[NSBezierPath bezierPathWithRoundedRect:pill xRadius:kPillRadius yRadius:kPillRadius] fill];
        }
        // Under glass the active fill is the pill below this view; painting
        // one here would put the flat tint back (:2470-2477).
        if (isActive && !layered) {
            [fgc(1.0) setFill];   // cr unset -> fg, options.cpp:1602
            NSRectFill(NSMakeRect(NSMinX(row), NSMinY(row) + 4, 3, row.size.height - 8));
        }
        const CGFloat textLeft = NSMinX(row) + kTextInset + kGutter;
        [titles[i] drawAtPoint:NSMakePoint(textLeft, top + 4) withAttributes:isActive ? activeAttrs : idleAttrs];
        [subs[i] drawAtPoint:NSMakePoint(textLeft, top + 4 + 15) withAttributes:subAttrs];
        [[NSString stringWithFormat:@"%ld", (long)(i + 1)] drawAtPoint:NSMakePoint(NSMinX(row) + kTextInset, top + 4) withAttributes:numAttrs];
    }
}
@end

@interface R3QARoot : NSView
@end
@implementation R3QARoot
- (BOOL)isOpaque { return NO; }
@end

// TerminalTitlebarFillView replica: a plain layer-backed fill behind the
// standard buttons, hitTest nil for its whole subtree (ui_csd_tabs.mm:124).
@interface R3QATitlebarFill : NSView
@end
@implementation R3QATitlebarFill
- (NSView*)hitTest:(NSPoint)p { (void)p; return nil; }
- (BOOL)isOpaque { return NO; }
@end

// TerminalPanelHeaderView replica: the layered panel's own band, the toggle
// glyph the product draws (ui_sidebar_tabs.mm:3151-3169), fg at 0.8. Flipped.
@interface R3QAHeaderView : NSView
@end
@implementation R3QAHeaderView
- (BOOL)isFlipped { return YES; }
- (BOOL)isOpaque { return NO; }
- (NSView*)hitTest:(NSPoint)p { (void)p; return nil; }
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    const NSRect button = NSMakeRect(14, (self.bounds.size.height - 28) / 2, 28, 28);
    const NSRect glyph = NSMakeRect(NSMidX(button) - 6.5, NSMidY(button) - 5.5, 13, 11);
    NSBezierPath* const frame = [NSBezierPath bezierPathWithRoundedRect:glyph xRadius:2.5 yRadius:2.5];
    frame.lineWidth = 1.3;
    [fgc(0.8) setStroke];
    [frame stroke];
    NSBezierPath* const rule = [NSBezierPath bezierPath];
    [rule moveToPoint:NSMakePoint(NSMinX(glyph) + 4.5, NSMinY(glyph))];
    [rule lineToPoint:NSMakePoint(NSMinX(glyph) + 4.5, NSMaxY(glyph))];
    rule.lineWidth = 1.3;
    [rule stroke];
}
@end

// --------------------------------------------------------- stack and shots

static BOOL r3WindowRect(CGWindowID wid, CGRect* out) {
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
// that is not mine sits above my backdrop and touches the capture rect.
// Glass samples what is BEHIND, so the gate watches the whole stack down to
// my backdrop, not just what is in front of the window (T4/T7).
static BOOL r3StackIsClean(CGWindowID mine, CGWindowID backdrop, CGRect capture) {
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
static void r3Settle(double seconds) {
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
} R3Ctx;

static BOOL r3Shoot(R3Ctx* ctx, const char* name) {
    r3Settle(0.30);
    CGRect wr;
    if (!r3WindowRect((CGWindowID)[ctx->probeWin windowNumber], &wr)) {
        fprintf(gLog, "SHOT %s: no rect from the window server\n", name);
        ctx->refused += 1; return NO;
    }
    NSScreen* const screen = [NSScreen screens][0];
    const NSRect sf = screen.frame;
    CGRect cap = CGRectMake(wr.origin.x - kRing, wr.origin.y - kRing,
                            wr.size.width + 2 * kRing, wr.size.height + 2 * kRing);
    if (cap.origin.x < 0) { cap.size.width += cap.origin.x; cap.origin.x = 0; }
    if (cap.origin.y < 0) { cap.size.height += cap.origin.y; cap.origin.y = 0; }
    if (CGRectGetMaxX(cap) > sf.size.width) { cap.size.width = sf.size.width - cap.origin.x; }
    if (CGRectGetMaxY(cap) > sf.size.height) { cap.size.height = sf.size.height - cap.origin.y; }
    fprintf(gLog, "SHOT %s: key=%d active=%d\n", name,
            (int)[ctx->probeWin isKeyWindow], (int)[NSApp isActive]);
    if (!r3StackIsClean((CGWindowID)[ctx->probeWin windowNumber],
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
    NSString* const side = [NSString stringWithFormat:@"%s/%s.rect", ctx->outdir, name];
    [[NSString stringWithFormat:@"%.0f %.0f %.0f %.0f %.0f %.0f %.0f %.0f %.2f\n",
      cap.origin.x, cap.origin.y, cap.size.width, cap.size.height,
      wr.origin.x, wr.origin.y, wr.size.width, wr.size.height,
      ctx->probeWin.backingScaleFactor] writeToFile:side atomically:YES encoding:NSUTF8StringEncoding error:NULL];
    ctx->shots += 1;
    return rc == 0;
}

static void r3Move(CGPoint p) {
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

static NSWindow* r3MakeBackdrop(NSScreen* screen, CGFloat field) {
    const NSRect sf = screen.frame;
    NSWindow* const w = [[NSWindow alloc] initWithContentRect:sf styleMask:NSWindowStyleMaskBorderless
                                                      backing:NSBackingStoreBuffered defer:NO];
    w.opaque = YES; w.hasShadow = NO; w.level = NSNormalWindowLevel;
    w.ignoresMouseEvents = YES;
    w.collectionBehavior = NSWindowCollectionBehaviorStationary | NSWindowCollectionBehaviorIgnoresCycle;
    R3QAFieldView* const v = [[R3QAFieldView alloc] initWithFrame:NSMakeRect(0, 0, sf.size.width, sf.size.height)];
    v->level = field;
    v.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    w.contentView = v;
    [w setFrame:sf display:YES];
    [w orderFrontRegardless];
    return w;
}

// The window backdrop, added the product's way: a sibling below the content
// view inside the frame view (platform_cocoa.mm:1385-1450). kind: glass,
// blur, off (nil).
static NSView* r3MakeBackdropView(NSWindow* win, NSView* root, const char* kind) {
    NSView* const frameView = root.superview != nil ? root.superview : root;
    NSView* backdrop = nil;
    if (strcmp(kind, "glass") == 0) {
#if R3QA_SDK_26
        if (@available(macOS 26.0, *)) {
            R3QAGlassBackdrop* const g = [[R3QAGlassBackdrop alloc] initWithFrame:frameView.bounds];
            g.style = NSGlassEffectViewStyleRegular;
            g.translatesAutoresizingMaskIntoConstraints = YES;
            g.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
            g.cornerRadius = kWindowRadius;
            g->concentricFloor = kWindowRadius;
            backdrop = g;
        }
#endif
    } else if (strcmp(kind, "blur") == 0) {
        R3QABlurBackdrop* const f = [[R3QABlurBackdrop alloc] initWithFrame:frameView.bounds];
        f.material = NSVisualEffectMaterialUnderWindowBackground;
        f.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        f.state = NSVisualEffectStateActive;
        f.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        backdrop = f;
    }
    if (backdrop != nil) { [frameView addSubview:backdrop positioned:NSWindowBelow relativeTo:root]; }
    return backdrop;
}

static void r3PrintRadii(const char* label, NSView* v) {
#if R3QA_SDK_27
    if (@available(macOS 27.0, *)) {
        NSViewCornerRadii* const r = v.effectiveCornerRadii;
        fprintf(gLog, "RADII %-38s effective=%s\n", label,
                r == nil ? "nil" : [[NSString stringWithFormat:@"tl=%.2f tr=%.2f bl=%.2f br=%.2f",
                                     r.topLeft, r.topRight, r.bottomLeft, r.bottomRight] UTF8String]);
        return;
    }
#endif
    fprintf(gLog, "RADII %-38s (pre-27, cornerRadius only)\n", label);
}

// The pill, built and parented exactly as applyPill (:1141-1251): inside the
// content view, BELOW the panel, Clear, radius 6, tint bg@fraction, fixed
// top distance (NSViewMinYMargin), interactive flag on 27 (inert: hitTest of
// the panel above takes every click).
#if R3QA_SDK_26
static NSView* r3MakePill(NSView* content, NSView* panel, NSRect pillInPanel, double tint) {
    NSView* sheet = nil;
    if (@available(macOS 26.0, *)) {
        const NSRect frame = [content convertRect:pillInPanel fromView:panel];
        NSGlassEffectView* const g = [[NSGlassEffectView alloc] initWithFrame:frame];
        g.style = NSGlassEffectViewStyleClear;
        g.cornerRadius = kPillRadius;
#if R3QA_SDK_27
        if (@available(macOS 27.0, *)) { g.effectIsInteractive = YES; }
#endif
        g.translatesAutoresizingMaskIntoConstraints = YES;
        g.autoresizingMask = NSViewMinYMargin;
        g.tintColor = bgc(tint / 100.0);
        [content addSubview:g positioned:NSWindowBelow relativeTo:panel];
        sheet = g;
    }
    return sheet;
}
#endif

static void r3PrintPill(NSView* pill, double tint) {
#if R3QA_SDK_26
    if (@available(macOS 26.0, *)) {
        NSGlassEffectView* const g = (NSGlassEffectView*)pill;
        NSColor* const t = [g.tintColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
        fprintf(gLog, "PILL class=%s style=%ld (Clear=1) cornerRadius=%.1f tint=(%.4f,%.4f,%.4f,%.4f) asked=%.2f\n",
                [g.className UTF8String], (long)g.style, (double)g.cornerRadius,
                t.redComponent, t.greenComponent, t.blueComponent, t.alphaComponent, tint / 100.0);
        r3PrintRadii("pill effective", g);
    }
#endif
}

// ------------------------------------------------------------------- scenes

// The shared window construction: borderless (pill/seam) or titled
// (titlebar/layered), backdrop, metal stand-in, panel. Returns the panel.
typedef struct {
    NSWindow* win;
    NSView* root;
    NSView* backdrop;
    R3QAMetal* metal;
    R3QAPanel* panel;
    NSView* frameView;
} R3Build;

static R3Build r3Build(const char* kind, double field, BOOL titled, BOOL bars,
                       BOOL glassPanel, BOOL tone, BOOL seam, BOOL coat, BOOL layered,
                       NSInteger active, NSInteger hover, CGFloat listTop, NSScreen* screen, NSWindow** backWinOut) {
    const NSRect sf = screen.frame;
    NSWindow* const backWin = r3MakeBackdrop(screen, field);
    *backWinOut = backWin;
    const NSRect pf = NSMakeRect(NSMidX(sf) - kProbeW / 2, NSMidY(sf) - kProbeH / 2, kProbeW, kProbeH);
    NSWindowStyleMask mask = titled ? (NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                       NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable)
                                    : NSWindowStyleMaskBorderless;
    R3QAWindow* const win = [[R3QAWindow alloc] initWithContentRect:pf styleMask:mask
                                                          backing:NSBackingStoreBuffered defer:NO];
    win.opaque = NO; win.backgroundColor = [NSColor clearColor]; win.hasShadow = NO;
    win.level = NSNormalWindowLevel;
    win.acceptsMouseMovedEvents = YES;
    if (titled) {
        // The product's defaults: transparentTitlebar true, autoHideChrome
        // true -> full-size content, title bar transparent, native title off.
        win.titlebarAppearsTransparent = YES;
        win.titleVisibility = NSWindowTitleHidden;
        win.styleMask |= NSWindowStyleMaskFullSizeContentView;
    }
    R3QARoot* const root = [[R3QARoot alloc] initWithFrame:NSMakeRect(0, 0, kProbeW, kProbeH)];
    win.contentView = root;
    NSView* const backdrop = r3MakeBackdropView(win, root, kind);
    R3QAMetal* const metal = [[R3QAMetal alloc] initWithFrame:root.bounds];
    metal->bars = bars;
    metal.wantsLayer = YES;   // the layered path masks this layer to the panel
    metal.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [root addSubview:metal];
    R3QAPanel* const panel = [[R3QAPanel alloc] initWithFrame:NSMakeRect(0, 0, kSidebarW, kProbeH)];
    panel->glass = glassPanel; panel->tone = tone; panel->seam = seam;
    panel->coat = coat; panel->layered = layered;
    panel->active = active; panel->hover = hover; panel->listTop = listTop;
    panel.autoresizingMask = NSViewHeightSizable;
    [root addSubview:panel];
    R3Build b = { win, root, backdrop, metal, panel, root.superview };
    return b;
}

static int scenePill(int argc, const char** argv, const char* outdir, const char* tag, double field) {
    const double tint = argNum(argc, argv, "--tint", 65);
    const BOOL havePill = (int)argNum(argc, argv, "--pill", 1) != 0;
    const BOOL tone = (int)argNum(argc, argv, "--tone", 1) != 0;
    NSScreen* const screen = [NSScreen screens][0];
    NSWindow* backWin = nil;
    R3Build b = r3Build("glass", field, NO, YES, YES, tone, NO, NO, NO, 0, -1, kListTop, screen, &backWin);
    NSView* pill = nil;
#if R3QA_SDK_26
    if (havePill) {
        const NSRect row0 = NSMakeRect(0, kListTop, kSidebarW, kRowH);
        const NSRect where = NSInsetRect(row0, kPillInset, 1);
        pill = r3MakePill(b.root, b.panel, where, tint);
    }
#endif
    R3Ctx ctx = { backWin, b.win, outdir, 0, 0 };
    fprintf(gLog, "PILL scene field=%.2f tint=%.0f havePill=%d tone=%d backdrop=%s\n",
            field, tint, (int)havePill, (int)tone, b.backdrop == nil ? "NIL" : [[b.backdrop className] UTF8String]);
    if (b.backdrop != nil) { r3PrintRadii("window backdrop", b.backdrop); }
    if (pill != nil) { r3PrintPill(pill, tint); }
    else { fprintf(gLog, "PILL absent (control frame)\n"); }
    [b.win makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    r3Settle(0.9);
    // Park the pointer off the window: no hover response rides along.
    const NSRect pf = b.win.frame;
    r3Move(CGPointMake(NSMinX(pf) - 90, NSHeight([[NSScreen screens][0] frame]) - (NSMinY(pf) - 90)));
    r3Settle(0.3);
    r3Shoot(&ctx, tag);
    fprintf(gLog, "DONE shots=%d refused=%d\n", ctx.shots, ctx.refused);
    fflush(gLog);
    [b.win orderOut:nil]; [backWin orderOut:nil];
    return ctx.refused == 0 ? 0 : 2;
}

static int sceneSeam(int argc, const char** argv, const char* outdir, const char* tag, double field) {
    const char* const kind = argStr(argc, argv, "--backdrop", "blur");
    const BOOL seam = (int)argNum(argc, argv, "--seam", 1) != 0;
    const BOOL tone = (int)argNum(argc, argv, "--tone", 0) != 0;
    const BOOL glass = strcmp(kind, "glass") == 0;
    NSScreen* const screen = [NSScreen screens][0];
    NSWindow* backWin = nil;
    // glass: the tone branch, no coat, no seam (the product never draws one
    // there). blur/off: the coat branch plus the separator when asked.
    R3Build b = r3Build(kind, field, NO, YES, glass, glass && tone, !glass && seam, !glass, NO, 0, -1, kListTop, screen, &backWin);
    R3Ctx ctx = { backWin, b.win, outdir, 0, 0 };
    fprintf(gLog, "SEAM scene field=%.2f backdrop=%s seam=%d tone=%d\n", field, kind, (int)seam, (int)tone);
    [b.win makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    r3Settle(0.9);
    const NSRect pf = b.win.frame;
    r3Move(CGPointMake(NSMinX(pf) - 90, NSHeight([[NSScreen screens][0] frame]) - (NSMinY(pf) - 90)));
    r3Settle(0.3);
    r3Shoot(&ctx, tag);
    fprintf(gLog, "DONE shots=%d refused=%d\n", ctx.shots, ctx.refused);
    fflush(gLog);
    [b.win orderOut:nil]; [backWin orderOut:nil];
    return ctx.refused == 0 ? 0 : 2;
}

static int sceneTitlebar(int argc, const char** argv, const char* outdir, const char* tag, double field) {
    const char* const kind = argStr(argc, argv, "--backdrop", "glass");
    const char* const stripKind = argStr(argc, argv, "--strip", "glass");
    NSScreen* const screen = [NSScreen screens][0];
    NSWindow* backWin = nil;
    R3Build b = r3Build(kind, field, YES, YES, strcmp(kind, "glass") == 0, YES, NO, strcmp(kind, "glass") != 0, NO, 0, -1, kListTop, screen, &backWin);
    // The title bar strip, parented the product's way: fill behind the
    // standard buttons in the title bar container (found via the zoom
    // button), the strip inside the fill (applyTitlebarColor :582-618).
    NSView* strip = nil;
    NSButton* const zoom = [b.win standardWindowButton:NSWindowZoomButton];
    NSView* const titlebar = zoom != nil ? zoom.superview : nil;
    R3QATitlebarFill* fill = nil;
    if (titlebar != nil) {
        fill = [[R3QATitlebarFill alloc] initWithFrame:titlebar.bounds];
        fill.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        fill.wantsLayer = YES;
        [titlebar addSubview:fill positioned:NSWindowBelow relativeTo:nil];
        if (strcmp(stripKind, "glass") == 0) {
#if R3QA_SDK_26
            if (@available(macOS 26.0, *)) {
                NSGlassEffectView* sheet = nil;
#if R3QA_SDK_27
                if (@available(macOS 27.0, *)) { sheet = [[R3QAGlassStrip alloc] initWithFrame:fill.bounds]; }
#endif
                if (sheet == nil) { sheet = [[NSGlassEffectView alloc] initWithFrame:fill.bounds]; }
                sheet.style = NSGlassEffectViewStyleClear;
                sheet.cornerRadius = 0;
                sheet.translatesAutoresizingMaskIntoConstraints = YES;
                sheet.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
                [fill addSubview:sheet];
                strip = sheet;
            }
#endif
            fill.layer.backgroundColor = NSColor.clearColor.CGColor;
        } else {
            // The flat tint branch: bg at windowTintAlpha, which at
            // backgroundOpacity 60 over a non-opaque content layer is 0.6.
            fill.layer.backgroundColor = bgc(kAlpha).CGColor;
        }
    }
    R3Ctx ctx = { backWin, b.win, outdir, 0, 0 };
    fprintf(gLog, "TITLEBAR scene field=%.2f backdrop=%s strip=%s titlebarH=%.1f\n",
            field, kind, stripKind, titlebar == nil ? -1.0 : (double)titlebar.bounds.size.height);
    if (strip != nil) { r3PrintRadii("titlebar strip", strip); }
    [b.win makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    r3Settle(0.9);
    const NSRect pf = b.win.frame;
    r3Move(CGPointMake(NSMinX(pf) - 90, NSHeight([[NSScreen screens][0] frame]) - (NSMinY(pf) - 90)));
    r3Settle(0.3);
    r3Shoot(&ctx, tag);
    fprintf(gLog, "DONE shots=%d refused=%d\n", ctx.shots, ctx.refused);
    fflush(gLog);
    [b.win orderOut:nil]; [backWin orderOut:nil];
    return ctx.refused == 0 ? 0 : 2;
}

static int sceneLayered(int argc, const char** argv, const char* outdir, const char* tag, double field) {
    (void)argc; (void)argv;
    NSScreen* const screen = [NSScreen screens][0];
    NSWindow* backWin = nil;
    // The layered window: titled, glass under everything, the panel a
    // rounded rect gap points clear of every edge the sidebar does not hold.
    R3Build b = r3Build("glass", field, YES, NO, NO, NO, NO, NO, YES, 0, 2, kLayeredListTop, screen, &backWin);
    // The panel rect in content points: left = the sidebar reserve (220),
    // top/right/bottom = panelGap (8). Composer::panelRect / chromeEdges.
    const NSRect panel = NSMakeRect(kSidebarW, kPanelGap, kProbeW - kSidebarW - kPanelGap, kProbeH - 2 * kPanelGap);
    const CGFloat radius = kPanelRadius;
    NSView* const frameView = b.root.superview;

    // The lower layer: surface colour at sidebarOpacity, the panel cut out
    // even-odd, shadow and hairline sublayers of the surface (applyLayers).
    NSView* const surface = [[NSView alloc] initWithFrame:frameView.bounds];
    surface.wantsLayer = YES;
    surface.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [frameView addSubview:surface positioned:NSWindowBelow relativeTo:b.root];
    surface.layer.backgroundColor = [shade(kPanelTint) colorWithAlphaComponent:kSidebarOpacity].CGColor;
    const NSRect panelInFrame = [frameView convertRect:panel fromView:b.root];
    CAShapeLayer* const hole = [CAShapeLayer layer];
    hole.fillRule = kCAFillRuleEvenOdd;
    hole.frame = surface.layer.bounds;
    CGMutablePathRef holePath = CGPathCreateMutable();
    CGPathAddRect(holePath, NULL, NSRectToCGRect(surface.bounds));
    CGPathAddRoundedRect(holePath, NULL, NSRectToCGRect(panelInFrame), radius, radius);
    hole.path = holePath;
    CGPathRelease(holePath);
    surface.layer.mask = hole;
    CGPathRef rounded = CGPathCreateWithRoundedRect(NSRectToCGRect(panelInFrame), radius, radius, NULL);
    CALayer* const shadow = [CALayer layer];
    shadow.shadowColor = NSColor.blackColor.CGColor;
    shadow.shadowOpacity = 0.28f;
    shadow.shadowRadius = 14;
    shadow.shadowOffset = CGSizeMake(-10, 0);
    shadow.frame = surface.layer.bounds;
    shadow.shadowPath = rounded;
    [surface.layer addSublayer:shadow];
    CAShapeLayer* const edge = [CAShapeLayer layer];
    edge.fillColor = nil;
    edge.lineWidth = 2;
    edge.frame = surface.layer.bounds;
    edge.path = rounded;
    edge.strokeColor = [fgc(0.08) CGColor];
    [surface.layer addSublayer:edge];
    CGPathRelease(rounded);

    // The upper layer's glass: Regular, the panel's size, UNTINTED - the
    // renderer paints the panel's colour over it at backgroundOpacity.
    NSView* panelGlass = nil;
#if R3QA_SDK_26
    if (@available(macOS 26.0, *)) {
        NSGlassEffectView* const g = [[NSGlassEffectView alloc] initWithFrame:panelInFrame];
        g.style = NSGlassEffectViewStyleRegular;
        g.translatesAutoresizingMaskIntoConstraints = YES;
        g.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        g.cornerRadius = radius;
        [frameView addSubview:g positioned:NSWindowBelow relativeTo:b.root];
        panelGlass = g;
    }
#endif
    // The metal stand-in clipped to the rounded panel: everything of the
    // content layer except the four corners stays (the even-odd keepPanel
    // path). The grid's own bars sit inside the panel, below its header.
    b.metal->bars = YES;
    CAShapeLayer* const clip = [CAShapeLayer layer];
    clip.fillRule = kCAFillRuleEvenOdd;
    clip.frame = b.metal.bounds;
    CGMutablePathRef clipPath = CGPathCreateMutable();
    CGPathAddRect(clipPath, NULL, NSRectToCGRect(b.root.bounds));
    CGPathAddRect(clipPath, NULL, NSRectToCGRect(panel));
    CGPathAddRoundedRect(clipPath, NULL, NSRectToCGRect(panel), radius, radius);
    clip.path = clipPath;
    CGPathRelease(clipPath);
    b.metal.layer.mask = clip;

    // The panel's header band: the top 36 pt, the toggle glyph the product
    // draws (TerminalPanelHeaderView :3151-3169), fg at 0.8.
    R3QAHeaderView* const header = [[R3QAHeaderView alloc] initWithFrame:NSMakeRect(NSMinX(panel), NSMaxY(panel) - 36, NSWidth(panel), 36)];
    header.autoresizingMask = NSViewMinYMargin;
    [b.root addSubview:header];
    // The title bar fill stands down on the layered window: clear, no strip
    // (applyTitlebarColor :611-613).
    NSButton* const zoom = [b.win standardWindowButton:NSWindowZoomButton];
    NSView* const titlebar = zoom != nil ? zoom.superview : nil;
    if (titlebar != nil) {
        R3QATitlebarFill* const fill = [[R3QATitlebarFill alloc] initWithFrame:titlebar.bounds];
        fill.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        fill.wantsLayer = YES;
        fill.layer.backgroundColor = NSColor.clearColor.CGColor;
        [titlebar addSubview:fill positioned:NSWindowBelow relativeTo:nil];
    }

    R3Ctx ctx = { backWin, b.win, outdir, 0, 0 };
    fprintf(gLog, "LAYERED scene field=%.2f panel=%.0fx%.0f@%.0f,%.0f surface=%s panelGlass=%s\n",
            field, (double)NSWidth(panel), (double)NSHeight(panel), (double)NSMinX(panel), (double)NSMinY(panel),
            surface == nil ? "NIL" : "up", panelGlass == nil ? "NIL" : [[panelGlass className] UTF8String]);
    // The pill must NOT exist on this path: walk the content subtree for any
    // NSGlassEffectView and name what is found (the half of the detection
    // discipline R3-test proved headless, asked of the live tree here).
#if R3QA_SDK_26
    if (@available(macOS 26.0, *)) {
        int glassInContent = 0;
        for (NSView* v in b.root.subviews) { if ([v isKindOfClass:[NSGlassEffectView class]]) { glassInContent += 1; } }
        fprintf(gLog, "LAYERED glass-in-content=%d (want 0: the pill lives only on the non-layered path)\n", glassInContent);
    }
#endif
    [b.win makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    r3Settle(0.9);
    const NSRect pf = b.win.frame;
    r3Move(CGPointMake(NSMinX(pf) - 90, NSHeight([[NSScreen screens][0] frame]) - (NSMinY(pf) - 90)));
    r3Settle(0.3);
    r3Shoot(&ctx, tag);
    fprintf(gLog, "DONE shots=%d refused=%d\n", ctx.shots, ctx.refused);
    fflush(gLog);
    [b.win orderOut:nil]; [backWin orderOut:nil];
    return ctx.refused == 0 ? 0 : 2;
}

int main(int argc, const char** argv) {
    @autoreleasepool {
        const char* const outdir = argStr(argc, argv, "--out", ".");
        const char* const scene = argStr(argc, argv, "--scene", "pill");
        const char* const tag = argStr(argc, argv, "--tag", "frame");
        const double field = argNum(argc, argv, "--field", 0.10);
        NSString* const logPath = [NSString stringWithFormat:@"%s/%s.log", outdir, tag];
        gLog = fopen([logPath UTF8String], "w");
        if (gLog == NULL) { gLog = stderr; }
        setvbuf(gLog, NULL, _IOLBF, 0);
        fprintf(gLog, "R3QA probe scene=%s tag=%s field=%.2f SDK26=%d SDK27=%d\n",
                scene, tag, field, R3QA_SDK_26, R3QA_SDK_27);
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        int rc;
        if (strcmp(scene, "pill") == 0) { rc = scenePill(argc, argv, outdir, tag, field); }
        else if (strcmp(scene, "seam") == 0) { rc = sceneSeam(argc, argv, outdir, tag, field); }
        else if (strcmp(scene, "titlebar") == 0) { rc = sceneTitlebar(argc, argv, outdir, tag, field); }
        else if (strcmp(scene, "layered") == 0) { rc = sceneLayered(argc, argv, outdir, tag, field); }
        else { fprintf(gLog, "unknown scene %s\n", scene); rc = 3; }
        fflush(gLog);
        if (gLog != stderr) { fclose(gLog); }
        return rc;
    }
}
