/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#include "ui_settings.h"

#if defined(__APPLE__)

#include "command_snippet.h"
#include "composer.h"
#include "configuration.h"
#include "options.h"
#include "settings_store.h"
#include "sidebar_rows.h"
#include "terminal_colors.h"
#include "toml.h"

#include <lib/vterm/listener.h>

#include <plt/window.h>

#include <std/alg/minmax.h>
#include <std/lib/buffer.h>
#include <std/mem/obj_pool.h>
#include <std/str/builder.h>

#define Point MacLegacyPoint
#define Rect MacLegacyRect

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

#undef Rect
#undef Point

// After AppKit, and it has to be: see the header.
#include "ui_window_tint.h"

#include <ctype.h>
#include <math.h>

// @available guards the runtime; building against an older SDK also needs
// the declarations to exist at all. Same pair as ui_sidebar_tabs.mm.
#if defined(MAC_OS_VERSION_26_0) && MAC_OS_X_VERSION_MAX_ALLOWED >= MAC_OS_VERSION_26_0
    #define UI_SDK_MACOS_26 1
#else
    #define UI_SDK_MACOS_26 0
#endif

using namespace stl;

namespace {
    // Settings window layout in points. Formerly shared with the Wayland
    // chrome via window_chrome.h (ChromeGeometry/ChromeMetrics, now deleted);
    // the Settings window keeps its own copy.
    constexpr CGFloat kSidebarWidth = 220;
    constexpr CGFloat kPanelGap = 8;
    constexpr CGFloat kPanelRadius = 12;
    constexpr CGFloat kWindowRadius = 12;
    constexpr CGFloat kHeaderHeight = 36;
    constexpr CGFloat kListTop = 40;

    NSString* text(StringView value) {
        return [[[NSString alloc] initWithBytes:value.data() length:value.length() encoding:NSUTF8StringEncoding] autorelease] ?: @"";
    }

    StringView utf8(NSString* value) {
        return {(const u8*)value.UTF8String, [value lengthOfBytesUsingEncoding:NSUTF8StringEncoding]};
    }

    enum class Update { Open, Published, Saved, Reload };

    NSString* displayName(NSString* key) {
        static NSString* const names[][2] = {
            {@"fontsize", @"Font size"},
            {@"bg", @"Upper glass"},
            {@"fg", @"Text color"},
            {@"cr", @"Cursor"},
            {@"rv", @"Reverse video"},
            {@"soft", @"Font smoothing"},
            {@"no-decorations", @"Hide window decorations"},
            {@"sidebarColor", @"Lower glass"},
            {@"backgroundOpacity", @"Upper glass opacity"},
            {@"sidebarOpacity", @"Lower glass opacity"},
            {@"syncColors", @"Sync colors"},
        };
        for (const auto& name : names) {
            if ([key isEqualToString:name[0]]) {
                return name[1];
            }
        }
        if ([key hasPrefix:@"color"] && key.length > 5 && [[NSCharacterSet decimalDigitCharacterSet] characterIsMember:[key characterAtIndex:5]]) {
            return [@"ANSI color " stringByAppendingString:[key substringFromIndex:5]];
        }
        NSMutableString* name = [NSMutableString stringWithString:[[key substringToIndex:1] uppercaseString]];
        for (NSUInteger i = 1; i < key.length; ++i) {
            unichar c = [key characterAtIndex:i];
            if (c >= 'A' && c <= 'Z') {
                [name appendString:@" "];
                c += 'a' - 'A';
            }
            [name appendFormat:@"%C", c == '-' ? (unichar)' ' : c];
        }
        return name;
    }

    NSString* ansiColorHint(StringView key) {
        static NSString* const hints[16] = {
            @"Black", @"Red", @"Green", @"Yellow",
            @"Blue", @"Magenta", @"Cyan", @"White",
            @"Bright black", @"Bright red", @"Bright green", @"Bright yellow",
            @"Bright blue", @"Bright magenta", @"Bright cyan", @"Bright white",
        };
        if (!key.startsWith(u8"color") || key.length() <= 5) {
            return nil;
        }
        unsigned index = 0;
        for (size_t i = 5; i < key.length(); ++i) {
            const u8 c = key[i];
            if (c < '0' || c > '9') {
                return nil;
            }
            index = index * 10 + (unsigned)(c - '0');
        }
        return index < 16 ? hints[index] : nil;
    }

    bool usesMonospaceText(StringView key) {
        return key == u8"geometry" || key == u8"quickGeometry" || key == u8"quickHotkey" ||
               key == u8"quickFullscreenHotkey" || key == u8"shell" || key == u8"directory" ||
               key == u8"bookmarksFile" || key == u8"cloneDirectory" || key == u8"quickCompanion" ||
               key == u8"dump";
    }

    bool needsRestart(StringView key) {
        return key.startsWith(u8"quick") || key == u8"shell" || key == u8"directory" || key == u8"login" ||
               key == u8"shellIntegration" || key == u8"bookmarksFile" || key == u8"no-decorations" ||
               key == u8"geometry" || key == u8"maximized" || key == u8"fullscreen" || key == u8"backgroundBlur" || key == u8"unicodeWidths";
    }

    NSString* rgbString(NSColor* color) {
        NSColor* rgb = [color colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
        if (!rgb) {
            return nil;
        }
        const auto byte = [](CGFloat v) { return (unsigned)lround(255 * max<CGFloat>(0, min<CGFloat>(1, v))); };
        return [NSString stringWithFormat:@"#%02x%02x%02x", byte(rgb.redComponent), byte(rgb.greenComponent), byte(rgb.blueComponent)];
    }

    NSString* normalizeColor(NSString* input) {
        StringView digits = utf8(input);
        if (digits.startsWith(u8"#")) {
            digits = digits.suffix(digits.length() - 1);
        }
        if (digits.length() != 3 && digits.length() != 6) {
            return nil;
        }
        for (const u8 c : digits) {
            if (!isxdigit(c)) {
                return nil;
            }
        }
        unsigned rgb = (unsigned)digits.stoh();
        if (digits.length() == 3) {
            rgb = ((rgb & 0xf00) << 8 | (rgb & 0xf0) << 4 | (rgb & 0xf)) * 17;
        }
        return [NSString stringWithFormat:@"#%06x", rgb];
    }

    NSTextField* label(NSView* parent, NSString* value, NSFont* font, NSColor* color) {
        NSTextField* field = [NSTextField labelWithString:value];
        field.font = font;
        field.textColor = color;
        field.lineBreakMode = NSLineBreakByTruncatingTail;
        [parent addSubview:field];
        return field;
    }

    void describe(NSView* view, NSString* title, NSString* help) {
        view.accessibilityLabel = title;
        view.accessibilityHelp = help;
        view.toolTip = help;
    }

    // Native macOS Liquid Glass backdrop on macOS 26+, frosted sidebar
    // vibrancy on older releases. Background only: no subviews, no focus.
    NSView* settingsGlass(NSRect frame, CGFloat radius, BOOL sidebarMaterial) {
#if UI_SDK_MACOS_26
        if (@available(macOS 26.0, *)) {
            NSGlassEffectView* glass = [[[NSGlassEffectView alloc] initWithFrame:frame] autorelease];
            glass.style = NSGlassEffectViewStyleRegular;
            glass.cornerRadius = radius;
            glass.translatesAutoresizingMaskIntoConstraints = YES;
            return glass;
        }
#endif
        NSVisualEffectView* view = [[[NSVisualEffectView alloc] initWithFrame:frame] autorelease];
        view.material = sidebarMaterial ? NSVisualEffectMaterialSidebar : NSVisualEffectMaterialUnderWindowBackground;
        view.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        view.state = NSVisualEffectStateFollowsWindowActiveState;
        view.wantsLayer = YES;
        view.layer.cornerRadius = radius;
        view.layer.masksToBounds = YES;
        return view;
    }

    void collectInstalledFonts(NSArray<NSString*>** outAll, NSSet<NSString*>** outMono) {
        static NSArray<NSString*>* cachedAll = nil;
        static NSSet<NSString*>* cachedMono = nil;
        if (!cachedAll) {
            NSFontManager* fm = NSFontManager.sharedFontManager;
            NSMutableSet<NSString*>* mono = [NSMutableSet setWithObject:@"monospace"];
            NSArray<NSString*>* fixedNames = [fm availableFontNamesWithTraits:NSFixedPitchFontMask];
            for (NSString* fontName in fixedNames) {
                NSFont* f = [NSFont fontWithName:fontName size:12];
                if (f.familyName.length) {
                    [mono addObject:f.familyName];
                }
            }
            NSMutableArray<NSString*>* families = [NSMutableArray arrayWithArray:fm.availableFontFamilies ?: @[]];
            [families sortUsingSelector:@selector(localizedCaseInsensitiveCompare:)];
            if (![families containsObject:@"monospace"]) {
                [families insertObject:@"monospace" atIndex:0];
            }
            cachedAll = [families copy];
            cachedMono = [mono copy];
        }
        *outAll = cachedAll;
        *outMono = cachedMono;
    }

    NSString* settingsSectionSymbol(NSString* section) {
        static NSString* const pairs[][2] = {
            {@"Appearance", @"paintbrush"},
            {@"Window & Tabs", @"macwindow"},
            {@"Behavior", @"slider.horizontal.3"},
            {@"Snippets", @"text.alignleft"},
            {@"Quick Terminal", @"terminal"},
            {@"Palette", @"paintpalette"},
            {@"Other", @"gearshape"},
        };
        for (const auto& pair : pairs) {
            if ([section isEqualToString:pair[0]]) {
                return pair[1];
            }
        }
        return @"gearshape";
    }
}

@class TerminalSettingsController;

@interface TerminalSettingsWindow: NSWindow
@end

// Observes live system Light/Dark and accent changes via AppKit's official
// appearance callback instead of manual appearance matching.
@interface TerminalSettingsRootView: NSView {
    @public
    TerminalSettingsController* controller;
}
@end

@interface TerminalSettingsSidebar: NSTableView
@end

@interface TerminalSettingsSidebarCell: NSTableCellView
@end

@interface TerminalSettingsTabRow: NSTableRowView {
    BOOL hovered;
    NSTrackingArea* tracking;
}
@property(nonatomic, retain) NSColor* fill;
@property(nonatomic, retain) NSColor* hoverFill;
- (void)clearHover;
@end

@interface TerminalSettingsDocument: NSView
@end

@interface TerminalSettingsCard: NSView
@end

@interface TerminalSettingsBadge: NSTextField
@property(nonatomic, retain) NSColor* pillColor;
@end

@interface TerminalSettingsResetButton: NSButton {
    BOOL hovered;
    NSTrackingArea* tracking;
}
@property(nonatomic, retain) NSColor* restTint;
@property(nonatomic, retain) NSColor* hoverTint;
@property(nonatomic, retain) NSColor* hoverBg;
- (void)clearHover;
@end

// NSTextField answers accessibilityValue from its own stringValue, which
// here is the basename; the full path has to reach VoiceOver too.
@interface TerminalSettingsPathField: NSTextField
@end

@interface TerminalSettingsColorWell: NSColorWell {
    BOOL wasContinuous;
}
@end

@interface TerminalSettingsFontButton: NSButton
@end

@class TerminalSettingsRow;

@interface TerminalSettingsFontPopover: NSViewController <NSSearchFieldDelegate, NSTableViewDataSource, NSTableViewDelegate, NSPopoverDelegate> {
    @public
    TerminalSettingsRow* ownerRow;
    NSPopover* popover;
    NSSearchField* filterField;
    NSSegmentedControl* scopeControl;
    NSView* listWrap;
    NSTableView* table;
    NSTextField* activeSummary;
    NSButton* clearFallbacks;
    NSArray<NSString*>* allFamilies;
    NSSet<NSString*>* monoFamilies;
    NSMutableArray<NSString*>* filtered;
    NSMutableArray<NSString*>* currentFonts;
}
- (void)openFrom:(NSView*)anchor fonts:(NSArray<NSString*>*)fonts;
- (void)closePopover;
@end

@interface TerminalSettingsRow: TerminalSettingsDocument <NSComboBoxDelegate, NSTextViewDelegate> {
    @public
    TerminalSettingsController* controller;
    SettingInfo info;
    SettingKind kind;
    NSInteger section;
    NSTextField* title;
    NSTextField* summary;
    TerminalSettingsBadge* timing;
    NSTextField* note;
    NSTextField* field;
    NSTextView* list;
    NSView* listFrame;
    NSScrollView* listBox;
    NSControl* choice;
    TerminalSettingsFontButton* fontButton;
    TerminalSettingsFontPopover* fontPopover;
    NSMutableArray<NSString*>* fontStack;
    TerminalSettingsResetButton* reset;
    NSView* separator;
    BOOL dirty;
    BOOL invalid;
    BOOL briefRepeated;
}
- (void)build:(SettingValue)type;
- (void)showValue:(StringView)value readOnly:(StringView)reason locked:(BOOL)locked restart:(BOOL)restart;
- (void)deactivateColor;
- (void)closeFontPopover;
- (void)applyFontStack:(NSArray<NSString*>*)fonts;
- (CGFloat)placeAt:(CGFloat)y x:(CGFloat)x width:(CGFloat)width showSeparator:(BOOL)showSeparator;
- (void)finishEditing:(id)sender;
- (void)restore;
@end

@interface TerminalSettingsSnippetsRow: TerminalSettingsRow <NSTableViewDataSource, NSTableViewDelegate> {
    @public
    NSTableView* table;
    NSScrollView* tableBox;
    NSTextField* noSnippets;
    NSButton* add;
    NSButton* edit;
    NSButton* remove;
    NSTextField* nameLabel;
    NSTextField* commandLabel;
    NSTextField* commandField;
    NSButton* save;
    NSButton* cancel;
    @private
    NSArray<NSArray<NSString*>*>* snippets;
    NSInteger editingIndex;
    BOOL editable;
    NSTextView* textEditor;
    unsigned editorOptions;
}
- (BOOL)matchesOptions;
- (NSString*)valueReplacingAtIndex:(NSInteger)index with:(NSString*)entry;
@end

@interface TerminalSettingsController: NSObject <NSWindowDelegate, NSSearchFieldDelegate, NSTableViewDataSource, NSTableViewDelegate> {
    @public
    Composer* composer;
    BOOL startedOpaque;
    BOOL shown;
    BOOL busy;
    BOOL queued;
    @private
    TerminalSettingsWindow* window;
    TerminalSettingsRootView* rootView;
    NSView* leftGroup;
    NSView* panel;
    NSView* windowGlass;
    NSView* surface;
    NSView* panelGlass;
    CAShapeLayer* hole;
    CALayer* shadow;
    CAShapeLayer* edge;
    NSSearchField* search;
    NSTableView* sidebar;
    NSScrollView* categories;
    NSScrollView* scroll;
    TerminalSettingsDocument* document;
    NSMutableArray<NSTextField*>* sections;
    NSMutableArray<TerminalSettingsCard*>* cards;
    NSMutableArray<TerminalSettingsRow*>* rows;
    NSTextField* empty;
    NSView* footerRule;
    NSImageView* pathIcon;
    NSTextField* path;
    NSView* statusBanner;
    NSTextField* status;
    NSButton* reload;
    BOOL statusIsError;
    NSColor* leftText;
    NSColor* leftDim;
    NSColor* panelText;
    NSColor* panelDim;
    NSColor* tabFill;
    NSColor* tabHover;
    NSColor* tabText;
    NSString* expectedPath;
    Buffer expectedFile;
    bool existed;
    BOOL locked;
    BOOL saveFailed;
    BOOL closeAfterSheet;
}
- (void)showSettings:(id)sender;
- (void)invalidate;
- (void)published;
- (void)synchronize:(Update)update;
- (void)findSettings;
- (void)layoutChrome;
- (void)applyTheme;
- (void)displayOptionsChanged:(NSNotification*)notification;
- (void)restyleTabs;
- (void)styleTabCell:(NSTableCellView*)cell row:(NSInteger)row;
- (void)arrange;
- (void)refreshRow:(TerminalSettingsRow*)row;
- (void)submit:(TerminalSettingsRow*)row value:(NSString*)value typed:(BOOL)typed;
- (void)error:(NSString*)message row:(TerminalSettingsRow*)row typed:(BOOL)typed;
- (void)deleteSnippet:(NSButton*)sender;
@end

namespace {
    struct SettingsUi final: Listener {
        Composer& composer;
        TerminalSettingsController* controller = [TerminalSettingsController new];
        NSMenuItem* item = [[NSMenuItem alloc] initWithTitle:@"Settings…" action:@selector(showSettings:) keyEquivalent:@","];
        NSMenuItem* separator = [[NSMenuItem separatorItem] retain];

        SettingsUi(Composer& composer_, NSMenu* menu, NSInteger index)
            : composer(composer_)
        {
            controller->composer = &composer;
            controller->startedOpaque = composer.opts && composer.opts->backgroundOpacity == 100;
            item.keyEquivalentModifierMask = NSEventModifierFlagCommand;
            item.target = controller;
            [menu insertItem:item atIndex:index];
            [menu insertItem:separator atIndex:index + 1];
            composer.configChangedListeners.pushBack(this);
        }

        ~SettingsUi() noexcept {
            item.target = nil;
            [item.menu removeItem:item];
            [separator.menu removeItem:separator];
            [item release];
            [separator release];
            [controller invalidate];
            [controller release];
        }

        void onListen(void*) override {
            // A SIGUSR1 can publish on a client fiber. AppKit runs on the
            // main stack; the block retains the controller, never a snapshot.
            TerminalSettingsController* target = controller;
            if (target->shown && !target->busy && !target->queued) {
                target->queued = YES;
                dispatch_async(dispatch_get_main_queue(), ^{
                    [target published];
                });
            }
        }
    };
}

void createSettingsUi(ObjPool& owner, Composer& composer) {
    if (!composer.window) {
        return;
    }
    const auto context = composer.window->renderContext();
    if (context.backend != plt::RenderBackend::Cocoa || !context.window) {
        return;
    }
    NSMenu* menu = NSApp.mainMenu.itemArray.firstObject.submenu;
    if (!menu) {
        return;
    }
    NSInteger index = menu.numberOfItems;
    for (NSMenuItem* item in menu.itemArray) {
        if (item.action == @selector(showSettings:)) {
            return;
        }
        if (item.action == @selector(hide:)) {
            index = [menu indexOfItem:item];
        }
    }
    owner.make<SettingsUi>(composer, menu, index);
}

@implementation TerminalSettingsWindow

- (BOOL)performKeyEquivalent:(NSEvent*)event {
    const auto flags = event.modifierFlags;
    if (event.type != NSEventTypeKeyDown || !(flags & NSEventModifierFlagCommand) ||
        (flags & (NSEventModifierFlagOption | NSEventModifierFlagControl)) || self.attachedSheet) {
        return [super performKeyEquivalent:event];
    }
    NSString* key = event.charactersIgnoringModifiers.lowercaseString;
    const BOOL shift = (flags & NSEventModifierFlagShift) != 0;
    if (!shift && [key isEqualToString:@"w"]) {
        [self performClose:self];
        return YES;
    }
    if (!shift && [key isEqualToString:@"f"]) {
        [(TerminalSettingsController*)self.delegate findSettings];
        return YES;
    }
    if ([self.firstResponder isKindOfClass:NSTextView.class]) {
        NSTextView* editor = (NSTextView*)self.firstResponder;
        if (([key isEqualToString:@"\r"] || [key isEqualToString:@"\x03"]) && [editor.delegate isKindOfClass:TerminalSettingsRow.class]) {
            [(TerminalSettingsRow*)editor.delegate finishEditing:editor];
            return YES;
        }
        SEL action = nullptr;
        if ([key isEqualToString:@"z"]) {
            action = shift ? @selector(redo:) : @selector(undo:);
        } else if (!shift && [key isEqualToString:@"a"]) {
            action = @selector(selectAll:);
        } else if (!shift && [key isEqualToString:@"c"]) {
            action = @selector(copy:);
        } else if (!shift && [key isEqualToString:@"v"]) {
            action = @selector(paste:);
        } else if (!shift && [key isEqualToString:@"x"]) {
            action = @selector(cut:);
        }
        if (action) {
            // The window can have a field editor while the app isn't key.
            // Never redirect paste or cut to another window's responder.
            if (NSApp.active && self.isKeyWindow && [NSApp sendAction:action to:nil from:self]) {
                return YES;
            }
            if (action == @selector(undo:)) {
                [editor.undoManager undo];
            } else if (action == @selector(redo:)) {
                [editor.undoManager redo];
            } else {
                return [NSApp sendAction:action to:editor from:self];
            }
            return YES;
        }
    }
    return [super performKeyEquivalent:event];
}

@end

@implementation TerminalSettingsRootView

- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    if (controller && controller->shown) {
        [controller applyTheme];
    }
}

@end

@implementation TerminalSettingsSidebar

- (void)keyDown:(NSEvent*)event {
    const unichar key = event.charactersIgnoringModifiers.length == 1 ? [event.charactersIgnoringModifiers characterAtIndex:0] : 0;
    if (!(event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagControl | NSEventModifierFlagOption)) &&
        (key == NSTabCharacter || key == NSBackTabCharacter)) {
        if ((event.modifierFlags & NSEventModifierFlagShift) || key == NSBackTabCharacter) {
            [(TerminalSettingsController*)self.window.delegate findSettings];
        } else {
            [self.window selectKeyViewFollowingView:self];
        }
        return;
    }
    [super keyDown:event];
}

@end

@implementation TerminalSettingsSidebarCell

- (void)layout {
    [super layout];
    const CGFloat W = self.bounds.size.width;
    const CGFloat H = self.bounds.size.height;
    const CGFloat iconSize = 15;
    const CGFloat iconX = 18;
    const CGFloat textX = iconX + iconSize + 9;
    const CGFloat textH = 18;
    self.imageView.frame = NSMakeRect(iconX, round((H - iconSize) / 2.0), iconSize, iconSize);
    self.textField.frame = NSMakeRect(textX, round((H - textH) / 2.0), max<CGFloat>(0, W - textX - 16), textH);
}

@end

@implementation TerminalSettingsTabRow

@synthesize fill, hoverFill;

- (void)dealloc {
    [fill release];
    [hoverFill release];
    [tracking release];
    [super dealloc];
}

- (BOOL)isOpaque {
    return NO;
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (tracking) {
        [self removeTrackingArea:tracking];
        [tracking release];
    }
    tracking = [[NSTrackingArea alloc] initWithRect:self.bounds
                                            options:NSTrackingMouseEnteredAndExited | NSTrackingInVisibleRect | NSTrackingActiveInKeyWindow
                                              owner:self userInfo:nil];
    [self addTrackingArea:tracking];
}

- (void)mouseEntered:(NSEvent*)event {
    hovered = YES;
    self.needsDisplay = YES;
}

- (void)mouseExited:(NSEvent*)event {
    hovered = NO;
    self.needsDisplay = YES;
}

- (void)clearHover {
    hovered = NO;
    self.needsDisplay = YES;
}

- (NSBackgroundStyle)interiorBackgroundStyle {
    return NSBackgroundStyleNormal;
}

// The pill is ours; the system's selection fill would sit under it.
- (void)drawSelectionInRect:(NSRect)dirtyRect {
}

- (void)drawBackgroundInRect:(NSRect)dirtyRect {
    const BOOL active = self.selected;
    if (!active && !hovered) {
        return;
    }
    const NSRect pill = NSInsetRect(self.bounds, 10, 2);
    NSBezierPath* const shape = [NSBezierPath bezierPathWithRoundedRect:pill xRadius:8 yRadius:8];
    [(active ? fill : hoverFill) setFill];
    [shape fill];
}

@end

@implementation TerminalSettingsDocument
- (BOOL)isFlipped {
    return YES;
}
@end

@implementation TerminalSettingsCard
- (BOOL)isFlipped {
    return YES;
}
@end

@implementation TerminalSettingsBadge

@synthesize pillColor;

- (void)dealloc {
    [pillColor release];
    [super dealloc];
}

- (void)drawRect:(NSRect)dirtyRect {
    if (pillColor) {
        [pillColor setFill];
        [[NSBezierPath bezierPathWithRoundedRect:self.bounds xRadius:self.bounds.size.height / 2.0 yRadius:self.bounds.size.height / 2.0] fill];
    }
    const NSSize sz = [self.cell cellSizeForBounds:self.bounds];
    const CGFloat textH = ceil(sz.height);
    const NSRect inset = NSMakeRect(6, floor((self.bounds.size.height - textH) / 2.0), max<CGFloat>(0, self.bounds.size.width - 12), textH);
    [self.cell drawInteriorWithFrame:inset inView:self];
}

@end

@implementation TerminalSettingsResetButton

@synthesize restTint, hoverTint, hoverBg;

- (void)dealloc {
    [restTint release];
    [hoverTint release];
    [hoverBg release];
    [tracking release];
    [super dealloc];
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (tracking) {
        [self removeTrackingArea:tracking];
        [tracking release];
    }
    tracking = [[NSTrackingArea alloc] initWithRect:self.bounds
                                            options:NSTrackingMouseEnteredAndExited | NSTrackingInVisibleRect | NSTrackingActiveInKeyWindow
                                              owner:self userInfo:nil];
    [self addTrackingArea:tracking];
}

- (void)mouseEntered:(NSEvent*)event {
    hovered = YES;
    self.contentTintColor = self.enabled ? (hoverTint ?: NSColor.labelColor) : restTint;
    self.needsDisplay = YES;
}

- (void)mouseExited:(NSEvent*)event {
    hovered = NO;
    self.contentTintColor = restTint;
    self.needsDisplay = YES;
}

- (void)clearHover {
    hovered = NO;
    self.contentTintColor = restTint;
    self.needsDisplay = YES;
}

- (void)drawRect:(NSRect)dirtyRect {
    if (hovered && self.enabled && hoverBg) {
        [hoverBg setFill];
        [[NSBezierPath bezierPathWithOvalInRect:NSInsetRect(self.bounds, 1, 1)] fill];
    }
    [super drawRect:dirtyRect];
}

@end

@implementation TerminalSettingsPathField
- (NSString*)accessibilityValue {
    return self.toolTip;
}
@end

@implementation TerminalSettingsColorWell

// The panel is shared. Limit live dragging to the picker while this
// well owns it; a single mouse-up sends the final selection to disk.
- (void)activate:(BOOL)exclusive {
    if (!self.active) {
        [super activate:YES];
        NSColorPanel* panel = NSColorPanel.sharedColorPanel;
        wasContinuous = panel.continuous;
        panel.continuous = NO;
    }
}

- (void)deactivate {
    if (self.active) {
        NSColorPanel.sharedColorPanel.continuous = wasContinuous;
    }
    [super deactivate];
}

@end

@implementation TerminalSettingsFontButton

- (void)drawRect:(NSRect)dirtyRect {
    [super drawRect:dirtyRect];
    if (@available(macOS 12.0, *)) {
        NSImageSymbolConfiguration* cfg = [[NSImageSymbolConfiguration configurationWithPointSize:10 weight:NSFontWeightSemibold]
            configurationByApplyingConfiguration:[NSImageSymbolConfiguration configurationWithHierarchicalColor:NSColor.labelColor]];
        NSImage* chevron = [[NSImage imageWithSystemSymbolName:@"chevron.up.chevron.down" accessibilityDescription:nil]
            imageWithSymbolConfiguration:cfg];
        if (chevron) {
            const CGFloat iconW = 10;
            const CGFloat iconH = 12;
            const NSRect iconRect = NSMakeRect(self.bounds.size.width - iconW - 8, round((self.bounds.size.height - iconH) / 2.0), iconW, iconH);
            [chevron drawInRect:iconRect fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:self.enabled ? 0.72 : 0.30 respectFlipped:YES hints:nil];
        }
    }
}

@end

@implementation TerminalSettingsFontPopover

- (void)dealloc {
    [self closePopover];
    [allFamilies release];
    [monoFamilies release];
    [filtered release];
    [currentFonts release];
    [super dealloc];
}

- (void)loadView {
    const CGFloat W = 296;
    const CGFloat H = 356;
    NSView* root = [[[NSView alloc] initWithFrame:NSMakeRect(0, 0, W, H)] autorelease];
    self.view = root;

    filterField = [[[NSSearchField alloc] initWithFrame:NSMakeRect(12, H - 38, W - 24, 26)] autorelease];
    filterField.placeholderString = @"Filter fonts…";
    filterField.delegate = self;
    filterField.target = self;
    filterField.action = @selector(rebuildFilter);
    filterField.sendsWholeSearchString = NO;
    [root addSubview:filterField];

    scopeControl = [[[NSSegmentedControl alloc] initWithFrame:NSMakeRect(12, H - 70, W - 24, 24)] autorelease];
    scopeControl.segmentCount = 2;
    [scopeControl setLabel:@"Monospace" forSegment:0];
    [scopeControl setLabel:@"All Fonts" forSegment:1];
    [scopeControl setWidth:(W - 24) / 2.0 forSegment:0];
    [scopeControl setWidth:(W - 24) / 2.0 forSegment:1];
    scopeControl.selectedSegment = 0;
    scopeControl.segmentStyle = NSSegmentStyleRounded;
    scopeControl.target = self;
    scopeControl.action = @selector(scopeChanged:);
    [root addSubview:scopeControl];

    listWrap = [[[NSView alloc] initWithFrame:NSMakeRect(12, 42, W - 24, H - 122)] autorelease];
    listWrap.wantsLayer = YES;
    listWrap.layer.cornerRadius = 6;
    listWrap.layer.borderWidth = 1;
    listWrap.layer.borderColor = [NSColor.labelColor colorWithAlphaComponent:0.12].CGColor;
    listWrap.layer.masksToBounds = YES;
    [root addSubview:listWrap];

    NSScrollView* sc = [[[NSScrollView alloc] initWithFrame:NSInsetRect(listWrap.bounds, 1, 1)] autorelease];
    sc.hasVerticalScroller = YES;
    sc.borderType = NSNoBorder;
    sc.drawsBackground = NO;
    sc.contentView.drawsBackground = NO;

    table = [[[NSTableView alloc] initWithFrame:sc.bounds] autorelease];
    table.headerView = nil;
    table.rowHeight = 28;
    table.intercellSpacing = NSZeroSize;
    table.backgroundColor = NSColor.clearColor;
    table.selectionHighlightStyle = NSTableViewSelectionHighlightStyleRegular;
    table.dataSource = self;
    table.delegate = self;
    table.target = self;
    table.action = @selector(rowClicked:);
    NSTableColumn* col = [[[NSTableColumn alloc] initWithIdentifier:@"Font"] autorelease];
    col.width = sc.bounds.size.width;
    col.resizingMask = NSTableColumnAutoresizingMask;
    [table addTableColumn:col];
    sc.documentView = table;
    [listWrap addSubview:sc];

    activeSummary = [NSTextField labelWithString:@""];
    activeSummary.frame = NSMakeRect(14, 12, W - 110, 18);
    activeSummary.font = [NSFont systemFontOfSize:11];
    activeSummary.textColor = NSColor.secondaryLabelColor;
    activeSummary.lineBreakMode = NSLineBreakByTruncatingTail;
    [root addSubview:activeSummary];

    clearFallbacks = [NSButton buttonWithTitle:@"Clear fallbacks" target:self action:@selector(clearFallbackFonts:)];
    clearFallbacks.bezelStyle = NSBezelStyleInline;
    clearFallbacks.bordered = NO;
    clearFallbacks.font = [NSFont systemFontOfSize:11 weight:NSFontWeightMedium];
    clearFallbacks.contentTintColor = NSColor.controlAccentColor;
    clearFallbacks.frame = NSMakeRect(W - 96, 11, 84, 20);
    clearFallbacks.hidden = YES;
    [root addSubview:clearFallbacks];
}

- (void)openFrom:(NSView*)anchor fonts:(NSArray<NSString*>*)fonts {
    if (!allFamilies) {
        NSArray<NSString*>* all = nil;
        NSSet<NSString*>* mono = nil;
        collectInstalledFonts(&all, &mono);
        allFamilies = [all retain];
        monoFamilies = [mono retain];
        filtered = [NSMutableArray new];
    }
    [currentFonts release];
    currentFonts = [[NSMutableArray alloc] initWithArray:fonts ?: @[@"monospace"]];
    if (!currentFonts.count) {
        [currentFonts addObject:@"monospace"];
    }
    if (!popover) {
        popover = [[NSPopover alloc] init];
        popover.contentViewController = self;
        popover.behavior = NSPopoverBehaviorTransient;
        popover.delegate = self;
    }
    popover.animates = !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    if (popover.shown) {
        [popover performClose:nil];
        return;
    }
    // Force view creation before touching controls.
    (void)self.view;
    if (listWrap) {
        NSAppearance* const appearance = anchor.effectiveAppearance ?: NSApp.effectiveAppearance;
        [appearance performAsCurrentDrawingAppearance:^{
            listWrap.layer.borderColor = [NSColor.labelColor colorWithAlphaComponent:0.14].CGColor;
        }];
    }
    filterField.stringValue = @"";
    // If primary font is non-monospace, switch scope to All Fonts so it is visible.
    NSString* primary = currentFonts.firstObject;
    scopeControl.selectedSegment = (!primary || [monoFamilies containsObject:primary]) ? 0 : 1;
    [self rebuildFilter];
    [self updateFooter];
    [popover showRelativeToRect:anchor.bounds ofView:anchor preferredEdge:NSRectEdgeMaxY];
    [self.view.window makeFirstResponder:filterField];
}

- (void)closePopover {
    if (popover) {
        if (popover.shown) {
            [popover performClose:nil];
        }
        popover.contentViewController = nil; // releases the popover's extra retain on self
        popover.delegate = nil;
        // Deferred free: cancelOperation: calls this from inside the popover's own
        // field editor; releasing now would free the view whose method is still on
        // the stack (the hazard ui_sidebar_tabs' popoverPick defers). The cycle is
        // already broken above, so draining later is safe.
        [popover autorelease];
        popover = nil;
    }
}

- (void)rebuildFilter {
    [filtered removeAllObjects];
    NSString* query = [filterField.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    const BOOL monoOnly = scopeControl.selectedSegment == 0;
    for (NSString* family in allFamilies) {
        if (monoOnly && ![monoFamilies containsObject:family] && ![currentFonts containsObject:family]) {
            continue;
        }
        if (query.length && ![family localizedCaseInsensitiveContainsString:query]) {
            continue;
        }
        [filtered addObject:family];
    }
    // Put currently active primary font first when query is empty.
    if (!query.length && currentFonts.count) {
        NSString* primary = currentFonts.firstObject;
        NSUInteger idx = [filtered indexOfObject:primary];
        if (idx != NSNotFound && idx > 0) {
            [filtered removeObjectAtIndex:idx];
            [filtered insertObject:primary atIndex:0];
        }
    }
    [table reloadData];
    NSInteger sel = currentFonts.count ? (NSInteger)[filtered indexOfObject:currentFonts.firstObject] : NSNotFound;
    if (sel != NSNotFound && sel >= 0) {
        [table selectRowIndexes:[NSIndexSet indexSetWithIndex:(NSUInteger)sel] byExtendingSelection:NO];
        [table scrollRowToVisible:sel];
    } else {
        [table deselectAll:nil];
    }
}

- (void)updateFooter {
    NSString* joined = [currentFonts componentsJoinedByString:@", "];
    activeSummary.stringValue = joined;
    activeSummary.toolTip = joined;
    clearFallbacks.hidden = currentFonts.count <= 1;
}

- (void)commitStack {
    [self updateFooter];
    [table reloadData];
    [ownerRow applyFontStack:currentFonts];
}

- (void)scopeChanged:(id)sender {
    [self rebuildFilter];
}

- (BOOL)control:(NSControl*)control textView:(NSTextView*)editor doCommandBySelector:(SEL)command {
    if (command == @selector(cancelOperation:)) {
        [self closePopover];
        return YES;
    }
    if (command == @selector(moveDown:) && filtered.count) {
        NSInteger next = table.selectedRow < 0 ? 0 : min<NSInteger>((NSInteger)filtered.count - 1, table.selectedRow + 1);
        [table selectRowIndexes:[NSIndexSet indexSetWithIndex:(NSUInteger)next] byExtendingSelection:NO];
        [table scrollRowToVisible:next];
        return YES;
    }
    if (command == @selector(moveUp:) && filtered.count) {
        NSInteger prev = table.selectedRow <= 0 ? 0 : table.selectedRow - 1;
        [table selectRowIndexes:[NSIndexSet indexSetWithIndex:(NSUInteger)prev] byExtendingSelection:NO];
        [table scrollRowToVisible:prev];
        return YES;
    }
    if (command == @selector(insertNewline:)) {
        [self applyTopOrTyped:control];
        return YES;
    }
    return NO;
}

- (void)applyTopOrTyped:(id)sender {
    NSString* chosen = nil;
    if (table.selectedRow >= 0 && (NSUInteger)table.selectedRow < filtered.count) {
        chosen = filtered[(NSUInteger)table.selectedRow];
    } else if (filtered.count) {
        chosen = filtered.firstObject;
    } else {
        NSString* typed = [filterField.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if (typed.length) {
            chosen = typed;
        }
    }
    if (!chosen) {
        return;
    }
    [self selectPrimary:chosen];
}

- (void)selectPrimary:(NSString*)family {
    if (currentFonts.count && [currentFonts.firstObject isEqualToString:family]) {
        return; // already primary: nothing changes, no commit, no config write, no Replace alert
    }
    [currentFonts removeObject:family]; // family is not at 0 here, so this only drops duplicates at 1..n-1
    if (currentFonts.count) {
        [currentFonts replaceObjectAtIndex:0 withObject:family];
    } else {
        [currentFonts addObject:family];
    }
    [self commitStack];
}

- (void)rowClicked:(id)sender {
    const NSInteger row = table.clickedRow >= 0 ? table.clickedRow : table.selectedRow;
    if (row >= 0 && (NSUInteger)row < filtered.count) {
        [self selectPrimary:filtered[(NSUInteger)row]];
    }
}

- (void)toggleFallback:(NSButton*)sender {
    const NSInteger row = [table rowForView:sender];
    if (row < 0 || (NSUInteger)row >= filtered.count) {
        return;
    }
    NSString* family = filtered[(NSUInteger)row];
    NSUInteger idx = [currentFonts indexOfObject:family];
    if (idx == 0) {
        return;
    }
    if (idx != NSNotFound) {
        [currentFonts removeObjectAtIndex:idx];
    } else {
        [currentFonts addObject:family];
    }
    [self commitStack];
}

- (void)clearFallbackFonts:(id)sender {
    if (currentFonts.count > 1) {
        NSString* primary = [[currentFonts.firstObject copy] autorelease];
        [currentFonts removeAllObjects];
        [currentFonts addObject:primary];
        [self commitStack];
    }
}

- (NSInteger)numberOfRowsInTableView:(NSTableView*)tableView {
    return (NSInteger)filtered.count;
}

- (NSView*)tableView:(NSTableView*)tableView viewForTableColumn:(NSTableColumn*)tableColumn row:(NSInteger)row {
    static NSString* const ident = @"FontCell";
    NSTableCellView* cell = [tableView makeViewWithIdentifier:ident owner:self];
    if (!cell) {
        cell = [[[NSTableCellView alloc] initWithFrame:NSMakeRect(0, 0, tableView.bounds.size.width, 28)] autorelease];
        cell.identifier = ident;

        NSImageView* check = [[[NSImageView alloc] initWithFrame:NSMakeRect(8, 7, 14, 14)] autorelease];
        check.imageScaling = NSImageScaleProportionallyDown;
        cell.imageView = check;
        [cell addSubview:check];

        NSTextField* lbl = [NSTextField labelWithString:@""];
        lbl.frame = NSMakeRect(28, 5, tableView.bounds.size.width - 62, 18);
        lbl.lineBreakMode = NSLineBreakByTruncatingTail;
        lbl.autoresizingMask = NSViewWidthSizable;
        cell.textField = lbl;
        [cell addSubview:lbl];

        NSButton* fb = [[[NSButton alloc] initWithFrame:NSMakeRect(tableView.bounds.size.width - 30, 4, 22, 20)] autorelease];
        fb.bordered = NO;
        fb.buttonType = NSButtonTypeMomentaryChange;
        fb.target = self;
        fb.action = @selector(toggleFallback:);
        fb.autoresizingMask = NSViewMinXMargin;
        fb.tag = 42;
        [cell addSubview:fb];
    }
    NSString* family = filtered[(NSUInteger)row];
    const NSUInteger stackIndex = [currentFonts indexOfObject:family];
    const BOOL isPrimary = stackIndex == 0;
    const BOOL isFallback = stackIndex != NSNotFound && stackIndex > 0;

    cell.textField.stringValue = family;
    NSFont* preview = [family isEqualToString:@"monospace"]
        ? [NSFont monospacedSystemFontOfSize:12.5 weight:isPrimary ? NSFontWeightSemibold : NSFontWeightRegular]
        : [NSFont fontWithName:family size:12.5];
    cell.textField.font = preview ?: [NSFont systemFontOfSize:12.5 weight:isPrimary ? NSFontWeightSemibold : NSFontWeightRegular];

    if (@available(macOS 11.0, *)) {
        NSString* sym = isPrimary ? @"checkmark" : isFallback ? @"circle.fill" : nil;
        cell.imageView.image = sym
            ? [[NSImage imageWithSystemSymbolName:sym accessibilityDescription:nil]
                imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:isPrimary ? 11 : 6 weight:NSFontWeightSemibold]]
            : nil;
        cell.imageView.contentTintColor = isPrimary ? NSColor.controlAccentColor : NSColor.secondaryLabelColor;
    }

    NSButton* fb = (NSButton*)[cell viewWithTag:42];
    fb.hidden = isPrimary;
    if (!isPrimary) {
        if (@available(macOS 11.0, *)) {
            NSString* sym = isFallback ? @"minus.circle" : @"plus.circle";
            fb.image = [[NSImage imageWithSystemSymbolName:sym accessibilityDescription:isFallback ? @"Remove fallback" : @"Add fallback"]
                imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:11.5 weight:NSFontWeightRegular]];
            fb.imagePosition = NSImageOnly;
            fb.contentTintColor = isFallback ? NSColor.systemRedColor : NSColor.tertiaryLabelColor;
        } else {
            fb.title = isFallback ? @"-" : @"+";
        }
        fb.toolTip = isFallback ? @"Remove fallback font" : @"Add as fallback font";
    }
    return cell;
}

@end

@implementation TerminalSettingsRow

- (void)dealloc {
    [fontPopover closePopover];
    if (fontPopover) {
        fontPopover->ownerRow = nil;
    }
    [fontPopover release];
    [fontStack release];
    [super dealloc];
}

- (void)build:(SettingValue)type {
    kind = type.kind;
    NSString* key = text(info.key);
    NSString* name = displayName(key);
    NSString* help = text(info.help);
    NSString* detail = [NSString stringWithFormat:@"%@ — %@", key, help];
    NSString* brief = [help componentsSeparatedByString:@";"].firstObject;
    if (info.key == u8"soft") {
        brief = @"−1: Classic. 0–100: Stem darkening.";
    } else if (info.key == u8"unicodeWidths") {
        brief = @"Unicode version. 0: Match system.";
    } else if (info.key == u8"font") {
        brief = @"Primary terminal font family (click to filter installed fonts)";
    } else if (info.key == u8"bg") {
        brief = @"Terminal panel (upper glass) background color";
    } else if (info.key == u8"fg") {
        brief = @"Terminal text color";
    } else if (info.key == u8"sidebarColor") {
        brief = @"Window surface & sidebar (lower glass) color";
    } else if (info.key == u8"syncColors") {
        brief = @"Auto-pick upper glass and readable text color from lower glass";
    } else if (info.key == u8"backgroundOpacity") {
        brief = @"Opacity of the terminal panel (upper glass), 0..100";
    } else if (info.key == u8"sidebarOpacity") {
        brief = @"Opacity of the window surface (lower glass), 0..100";
    } else if (kind == SettingKind::List) {
        brief = [@"One per line. " stringByAppendingString:brief];
    } else if (NSString* ansi = ansiColorHint(info.key)) {
        brief = ansi;
    }
    // A brief that only repeats the name is visual noise; the full help
    // stays in the tooltip and the search.
    briefRepeated = [brief caseInsensitiveCompare:name] == NSOrderedSame;
    title = label(self, name, [NSFont systemFontOfSize:13 weight:NSFontWeightMedium], NSColor.labelColor);
    NSFont* small = [NSFont systemFontOfSize:11.5];
    summary = label(self, brief, small, NSColor.secondaryLabelColor);
    summary.hidden = briefRepeated;
    summary.maximumNumberOfLines = 4;
    summary.cell.usesSingleLineMode = NO;
    summary.lineBreakMode = NSLineBreakByWordWrapping;
    summary.cell.truncatesLastVisibleLine = YES;

    timing = [[[TerminalSettingsBadge alloc] initWithFrame:NSZeroRect] autorelease];
    timing.stringValue = @"";
    timing.editable = NO;
    timing.selectable = NO;
    timing.bordered = NO;
    timing.drawsBackground = NO;
    timing.alignment = NSTextAlignmentCenter;
    timing.font = [NSFont systemFontOfSize:10 weight:NSFontWeightMedium];
    timing.hidden = YES;
    [self addSubview:timing];

    note = label(self, @"", [NSFont systemFontOfSize:11], NSColor.secondaryLabelColor);
    note.maximumNumberOfLines = 2;
    note.cell.usesSingleLineMode = NO;
    note.lineBreakMode = NSLineBreakByWordWrapping;
    note.hidden = YES;

    title.accessibilityHelp = title.toolTip = summary.toolTip = detail;

    reset = [[[TerminalSettingsResetButton alloc] initWithFrame:NSZeroRect] autorelease];
    reset.bordered = NO;
    reset.bezelStyle = NSBezelStyleInline;
    reset.buttonType = NSButtonTypeMomentaryChange;
    reset.target = self;
    reset.action = @selector(changed:);
    if (@available(macOS 11.0, *)) {
        reset.image = [[NSImage imageWithSystemSymbolName:@"arrow.counterclockwise" accessibilityDescription:@"Reset"]
            imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:11.5 weight:NSFontWeightMedium]];
        reset.imagePosition = NSImageOnly;
        reset.imageScaling = NSImageScaleProportionallyDown;
    } else {
        reset.title = @"Reset";
        reset.font = [NSFont systemFontOfSize:11];
    }
    reset.focusRingType = NSFocusRingTypeExterior;
    [self addSubview:reset];
    NSString* resetName = [@"Reset " stringByAppendingString:name];
    reset.accessibilityLabel = resetName;
    reset.accessibilityTitle = @"Reset";
    reset.accessibilityHelp = detail;
    reset.toolTip = [resetName stringByAppendingString:@" to default"];

    separator = [[[NSView alloc] initWithFrame:NSZeroRect] autorelease];
    separator.wantsLayer = YES;
    [self addSubview:separator];

    switch (kind) {
        case SettingKind::Flag: {
            if (@available(macOS 10.15, *)) {
                NSSwitch* sw = [[[NSSwitch alloc] initWithFrame:NSZeroRect] autorelease];
                sw.controlSize = NSControlSizeSmall;
                [sw sizeToFit];
                choice = sw;
            } else {
                NSButton* check = [NSButton checkboxWithTitle:@"" target:self action:@selector(changed:)];
                choice = check;
            }
            break;
        }
        case SettingKind::Integer: {
            NSStepper* step = [[[NSStepper alloc] initWithFrame:NSZeroRect] autorelease];
            step.minValue = type.min;
            step.maxValue = type.max;
            step.increment = 1;
            step.valueWraps = NO;
            [step sizeToFit];
            choice = step;
            field = [NSTextField textFieldWithString:@""];
            field.alignment = NSTextAlignmentRight;
            field.font = [NSFont monospacedDigitSystemFontOfSize:13 weight:NSFontWeightRegular];
            break;
        }
        case SettingKind::Choice:
            if (type.choices.empty()) {
                NSComboBox* combo = [[[NSComboBox alloc] initWithFrame:NSZeroRect] autorelease];
                const auto add = [&](const TerminalColorScheme* schemes, size_t count) {
                    for (size_t i = 0; i < count; ++i) {
                        [combo addItemWithObjectValue:text(schemes[i].name)];
                    }
                };
                add(TerminalColorScheme::builtins(), TerminalColorScheme::builtinCount());
                add(TerminalColorScheme::all(), TerminalColorScheme::count());
                combo.completes = YES;
                combo.font = [NSFont systemFontOfSize:13];
                field = combo;
            } else {
                NSPopUpButton* popup = [[[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO] autorelease];
                [popup addItemsWithTitles:[text(type.choices) componentsSeparatedByString:@","]];
                popup.focusRingType = NSFocusRingTypeExterior;
                choice = popup;
            }
            break;
        case SettingKind::Color: {
            NSColorWell* well = [[[TerminalSettingsColorWell alloc] initWithFrame:NSZeroRect] autorelease];
            well.continuous = NO;
            if (@available(macOS 14.0, *)) {
                well.supportsAlpha = NO;
            }
            choice = well;
            field = [NSTextField textFieldWithString:@""];
            field.placeholderString = @"Automatic";
            field.font = [NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular];
            break;
        }
        case SettingKind::Text:
            field = [NSTextField textFieldWithString:@""];
            field.font = usesMonospaceText(info.key) ? [NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular]
                                                     : [NSFont systemFontOfSize:13];
            break;
        case SettingKind::List: {
            if (info.key == u8"font") {
                fontStack = [NSMutableArray new];
                fontButton = [[[TerminalSettingsFontButton alloc] initWithFrame:NSZeroRect] autorelease];
                fontButton.bezelStyle = NSBezelStyleRounded;
                fontButton.alignment = NSTextAlignmentLeft;
                fontButton.lineBreakMode = NSLineBreakByTruncatingTail;
                fontButton.font = [NSFont systemFontOfSize:13];
                fontButton.target = self;
                fontButton.action = @selector(openFontPicker:);
                fontButton.focusRingType = NSFocusRingTypeExterior;
                [self addSubview:fontButton];
                describe(fontButton, name, detail);
                break;
            }
            listFrame = [[[NSView alloc] initWithFrame:NSZeroRect] autorelease];
            listFrame.wantsLayer = YES;
            listFrame.layer.cornerRadius = 6;
            listFrame.layer.borderWidth = 1;
            listFrame.layer.masksToBounds = YES;
            listBox = [NSTextView scrollableTextView];
            listBox.borderType = NSNoBorder;
            listBox.hasVerticalScroller = YES;
            listBox.drawsBackground = NO;
            listBox.contentView.drawsBackground = NO;
            list = (NSTextView*)listBox.documentView;
            list.richText = NO;
            list.importsGraphics = NO;
            list.allowsUndo = YES;
            list.automaticQuoteSubstitutionEnabled = NO;
            list.automaticDashSubstitutionEnabled = NO;
            list.automaticTextReplacementEnabled = NO;
            list.automaticSpellingCorrectionEnabled = NO;
            list.smartInsertDeleteEnabled = NO;
            list.textContainerInset = NSMakeSize(5, 5);
            list.font = [NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular];
            list.delegate = self;
            [listFrame addSubview:listBox];
            [self addSubview:listFrame];
            describe(list, name, [detail stringByAppendingString:@". One per line. Command-Return to save."]);
            break;
        }
        case SettingKind::Unavailable:
            break;
    }
    if (field) {
        field.delegate = self;
        field.target = self;
        field.action = @selector(finishEditing:);
        field.cell.sendsActionOnEndEditing = NO;
        field.cell.usesSingleLineMode = YES;
        field.cell.scrollable = YES;
        field.cell.allowsUndo = YES;
        field.bezeled = YES;
        field.bezelStyle = NSTextFieldRoundedBezel;
        field.drawsBackground = YES;
        field.focusRingType = NSFocusRingTypeExterior;
        [self addSubview:field];
        describe(field, name, detail);
    }
    if (choice) {
        choice.target = self;
        choice.action = @selector(changed:);
        [self addSubview:choice];
        NSString* action = kind == SettingKind::Integer ? @"Adjust " : kind == SettingKind::Color ? @"Pick " : @"";
        describe(choice, [action stringByAppendingString:name], detail);
    }
}

- (void)deactivateColor {
    if (kind == SettingKind::Color && ((NSColorWell*)choice).active) {
        [(NSColorWell*)choice deactivate];
        [NSColorPanel.sharedColorPanel orderOut:self];
    }
}

- (void)closeFontPopover {
    [fontPopover closePopover];
}

- (void)openFontPicker:(id)sender {
    if (controller->busy || !controller->shown || !fontButton.enabled) {
        return;
    }
    if (!fontPopover) {
        fontPopover = [[TerminalSettingsFontPopover alloc] init];
        fontPopover->ownerRow = self;
    }
    [fontPopover openFrom:fontButton fonts:fontStack];
}

- (void)applyFontStack:(NSArray<NSString*>*)fonts {
    if (controller->busy || !controller->shown) {
        return;
    }
    NSString* joined = [fonts componentsJoinedByString:@"\n"];
    [controller submit:self value:joined typed:NO];
}

- (void)showValue:(StringView)value readOnly:(StringView)reason locked:(BOOL)locked restart:(BOOL)restart {
    NSString* badgeText = restart ? @"Restart" : info.key == u8"dump" ? @"New session" : @"";
    timing.stringValue = badgeText;
    timing.hidden = badgeText.length == 0;
    if (kind == SettingKind::Unavailable) {
        reason = u8"Unavailable";
    }
    if (!invalid) {
        note.stringValue = note.toolTip = text(reason);
        note.textColor = NSColor.secondaryLabelColor;
    } else {
        note.textColor = NSColor.systemRedColor;
    }
    note.hidden = note.stringValue.length == 0;
    const BOOL enabled = !locked && reason.empty();
    const BOOL draft = dirty || invalid;
    reset.enabled = choice.enabled = enabled;
    fontButton.enabled = enabled;
    if (!enabled) {
        [self closeFontPopover];
    }
    reset.alphaValue = enabled ? 1.0 : 0.35;
    if (!draft) {
        field.enabled = enabled;
        list.editable = list.selectable = enabled;
    }
    NSString* current = field || list || fontButton ? text(value) : nil;
    if (fontButton) {
        [fontStack removeAllObjects];
        for (NSString* line in [current componentsSeparatedByString:@"\n"]) {
            NSString* trimmed = [line stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
            if (trimmed.length) {
                [fontStack addObject:trimmed];
            }
        }
        NSString* primary = fontStack.firstObject ?: @"monospace";
        NSString* labelTitle = fontStack.count > 1
            ? [NSString stringWithFormat:@"%@ (+%lu)", primary, (unsigned long)(fontStack.count - 1)]
            : primary;
        fontButton.title = [@" " stringByAppendingString:labelTitle];
        fontButton.toolTip = [fontStack componentsJoinedByString:@", "];
    }
    if (kind == SettingKind::Flag) {
        if (@available(macOS 10.15, *)) {
            ((NSSwitch*)choice).state = value == u8"true" ? NSControlStateValueOn : NSControlStateValueOff;
        } else {
            ((NSButton*)choice).state = value == u8"true" ? NSControlStateValueOn : NSControlStateValueOff;
        }
    } else if (kind == SettingKind::Integer) {
        choice.integerValue = current.integerValue;
    } else if (kind == SettingKind::Color) {
        const unsigned rgb = value.empty() ? 0 : (unsigned)value.suffix(6).stoh();
        NSColorWell* well = (NSColorWell*)choice;
        if (!enabled) {
            [self deactivateColor];
        }
        well.color = value.empty() ? NSColor.clearColor : [NSColor colorWithSRGBRed:(rgb >> 16) / 255.0 green:((rgb >> 8) & 255) / 255.0 blue:(rgb & 255) / 255.0 alpha:1];
    } else if (kind == SettingKind::Choice && choice) {
        [(NSPopUpButton*)choice selectItemWithTitle:text(value)];
    }
    if (!draft) {
        if (kind == SettingKind::Choice && field) {
            NSComboBox* combo = (NSComboBox*)field;
            if (combo.indexOfSelectedItem < 0 || ![combo.objectValueOfSelectedItem isEqualToString:current]) {
                [combo selectItemWithObjectValue:current];
            }
        }
        if (field && ![(field.currentEditor.string ?: field.stringValue) isEqualToString:current]) {
            field.stringValue = current;
            field.currentEditor.string = current;
        }
        if (list && ![list.string isEqualToString:current]) {
            [list.undoManager removeAllActionsWithTarget:list];
            list.string = current;
        }
    }
}

- (CGFloat)placeAt:(CGFloat)y x:(CGFloat)x width:(CGFloat)width showSeparator:(BOOL)showSeparator {
    const CGFloat padX = 14;
    const CGFloat padY = 11;
    const CGFloat resetSize = 24;
    const CGFloat resetX = width - padX - resetSize;
    const CGFloat controlRight = resetX - 10;
    const CGFloat maxControlW = min<CGFloat>(216, max<CGFloat>(148, floor(width * 0.40)));

    CGFloat controlW = 0;
    CGFloat controlH = 24;
    CGFloat listH = 0;
    if (fontButton) {
        controlW = maxControlW;
        controlH = 26;
    } else if (listBox) {
        NSUInteger lines = 1;
        NSString* const s = list.string;
        for (NSUInteger i = 0; i < s.length; i += 1) {
            if ([s characterAtIndex:i] == '\n') {
                lines += 1;
            }
        }
        listH = min<CGFloat>(92, max<CGFloat>(30, lines * 17 + 12));
        controlW = maxControlW;
        controlH = listH;
    } else if (kind == SettingKind::Flag && choice) {
        const NSSize sz = choice.fittingSize;
        controlW = sz.width > 0 ? sz.width : 32;
        controlH = sz.height > 0 ? sz.height : 18;
    } else if (kind == SettingKind::Integer) {
        controlW = 74 + 5 + 19;
        controlH = 24;
    } else if (kind == SettingKind::Color) {
        controlW = 38 + 8 + 90;
        controlH = 24;
    } else if (kind == SettingKind::Choice && choice) {
        controlW = min<CGFloat>(168, maxControlW);
        controlH = 25;
    } else if (field) {
        controlW = maxControlW;
        controlH = 24;
    }

    const CGFloat controlX = controlRight - controlW;
    const CGFloat labelX = padX;
    const CGFloat labelW = max<CGFloat>(100, controlX - labelX - 16);

    const NSSize titleFit = [title.cell cellSizeForBounds:NSMakeRect(0, 0, labelW, 20)];
    const CGFloat titleH = 18;
    CGFloat badgeW = 0;
    const CGFloat badgeH = 17;
    if (!timing.hidden) {
        const NSSize badgeFit = [timing.cell cellSizeForBounds:NSMakeRect(0, 0, 120, badgeH)];
        badgeW = ceil(badgeFit.width) + 12;
    }
    const BOOL badgeInline = !timing.hidden && (ceil(titleFit.width) + 8 + badgeW <= labelW);
    const CGFloat titleW = badgeInline ? min<CGFloat>(ceil(titleFit.width) + 2, labelW - badgeW - 8) : labelW;

    CGFloat leftY = padY;
    const CGFloat titleY = leftY;
    leftY += titleH;
    CGFloat badgeY = titleY;
    if (!timing.hidden && !badgeInline) {
        leftY += 3;
        badgeY = leftY;
        leftY += badgeH;
    }

    CGFloat summaryY = leftY;
    CGFloat summaryH = 0;
    if (!summary.hidden) {
        const NSSize sumFit = [summary.cell cellSizeForBounds:NSMakeRect(0, 0, labelW, CGFLOAT_MAX)];
        summaryH = min<CGFloat>(64, max<CGFloat>(15, ceil(sumFit.height)));
        leftY += 3;
        summaryY = leftY;
        leftY += summaryH;
    }

    CGFloat noteY = leftY;
    CGFloat noteH = 0;
    if (!note.hidden) {
        const NSSize noteFit = [note.cell cellSizeForBounds:NSMakeRect(0, 0, labelW, CGFLOAT_MAX)];
        noteH = min<CGFloat>(34, max<CGFloat>(14, ceil(noteFit.height)));
        leftY += 4;
        noteY = leftY;
        leftY += noteH;
    }

    const CGFloat leftTotalH = leftY - padY;
    const CGFloat contentH = max<CGFloat>(leftTotalH, max<CGFloat>(controlH, resetSize));
    const CGFloat height = max<CGFloat>(44, ceil(contentH + padY * 2));
    const CGFloat leftOffset = floor((height - leftTotalH) / 2.0) - padY;

    self.frame = NSMakeRect(x, y, width, height);
    title.frame = NSMakeRect(labelX, titleY + leftOffset, titleW, titleH);
    if (!timing.hidden) {
        if (badgeInline) {
            timing.frame = NSMakeRect(labelX + titleW + 6, titleY + leftOffset + 1, badgeW, badgeH);
        } else {
            timing.frame = NSMakeRect(labelX, badgeY + leftOffset, badgeW, badgeH);
        }
    }
    if (!summary.hidden) {
        summary.frame = NSMakeRect(labelX, summaryY + leftOffset, labelW, summaryH);
    }
    if (!note.hidden) {
        note.frame = NSMakeRect(labelX, noteY + leftOffset, labelW, noteH);
    }

    const CGFloat controlY = round((height - controlH) / 2.0);
    reset.frame = NSMakeRect(resetX, round((height - resetSize) / 2.0), resetSize, resetSize);

    if (fontButton) {
        fontButton.frame = NSMakeRect(controlX, controlY, controlW, controlH);
    } else if (listFrame) {
        listFrame.frame = NSMakeRect(controlX, controlY, controlW, listH);
        listBox.frame = NSInsetRect(listFrame.bounds, 1, 1);
    } else if (kind == SettingKind::Integer) {
        const NSSize stepSz = choice.fittingSize;
        const CGFloat stepW = stepSz.width > 0 ? stepSz.width : 19;
        const CGFloat stepH = stepSz.height > 0 ? stepSz.height : 24;
        field.frame = NSMakeRect(controlX, controlY, 74, 24);
        choice.frame = NSMakeRect(controlX + 74 + 5, round((height - stepH) / 2.0), stepW, stepH);
    } else if (kind == SettingKind::Color) {
        choice.frame = NSMakeRect(controlX, controlY, 38, 24);
        field.frame = NSMakeRect(controlX + 38 + 8, controlY, 90, 24);
    } else if (field) {
        field.frame = NSMakeRect(controlX, controlY, controlW, 24);
    } else if (choice) {
        choice.frame = NSMakeRect(controlX, controlY, controlW, controlH);
    }

    separator.hidden = !showSeparator;
    separator.frame = NSMakeRect(padX, height - 1, max<CGFloat>(0, width - padX * 2), 1);
    return y + height;
}

- (void)changed:(NSControl*)sender {
    if (controller->busy || !controller->shown) {
        return;
    }
    NSString* value = nil;
    if (sender != reset) {
        if (kind == SettingKind::Flag) {
            if (@available(macOS 10.15, *)) {
                value = ((NSSwitch*)choice).state == NSControlStateValueOn ? @"true" : @"false";
            } else {
                value = ((NSButton*)choice).state == NSControlStateValueOn ? @"true" : @"false";
            }
        } else if (kind == SettingKind::Choice) {
            value = ((NSPopUpButton*)choice).titleOfSelectedItem;
        } else if (kind == SettingKind::Integer) {
            value = [NSString stringWithFormat:@"%ld", (long)choice.integerValue];
        } else if (kind == SettingKind::Color) {
            value = rgbString(((NSColorWell*)choice).color);
            if (!value) {
                [controller error:@"Choose a color that can be converted to sRGB" row:self typed:NO];
                return;
            }
        }
    }
    [controller submit:self value:value typed:NO];
}

- (void)comboBoxSelectionDidChange:(NSNotification*)notification {
    NSComboBox* combo = notification.object;
    if (!controller->busy && controller->shown && combo.indexOfSelectedItem >= 0) {
        dirty = NO;
        [controller submit:self value:combo.objectValueOfSelectedItem typed:NO];
    }
}

- (void)controlTextDidChange:(NSNotification*)notification {
    // AppKit can deliver the text change after the selection notification.
    // An already committed selection must not become a second edit on blur.
    if (kind == SettingKind::Choice && !controller->busy && controller->shown) {
        NSComboBox* combo = (NSComboBox*)field;
        NSString* input = combo.currentEditor.string ?: combo.stringValue;
        if (combo.indexOfSelectedItem >= 0 && [combo.objectValueOfSelectedItem isEqualToString:input] &&
            utf8(input) == controller->composer->opts->colorSchemeName) {
            return;
        }
    }
    [self textDidChange:notification];
}

- (void)textDidChange:(NSNotification*)notification {
    if (!controller->busy && controller->shown) {
        dirty = YES;
    }
}

- (void)finishEditing:(id)sender {
    if (dirty && !controller->busy && controller->shown) {
        dirty = NO;
        [controller submit:self value:list ? list.string : (field.currentEditor.string ?: field.stringValue) typed:YES];
    }
}

- (void)controlTextDidEndEditing:(NSNotification*)notification {
    if ([notification.userInfo[NSTextMovementUserInfoKey] integerValue] == NSTextMovementCancel) {
        [self restore];
    } else {
        [self finishEditing:notification.object];
    }
}

- (void)textDidEndEditing:(NSNotification*)notification {
    [self finishEditing:notification.object];
}

- (BOOL)control:(NSControl*)control textView:(NSTextView*)editor doCommandBySelector:(SEL)command {
    if (command == @selector(cancelOperation:)) {
        dirty = NO;
        [control abortEditing];
        [self restore];
        return YES;
    }
    return NO;
}

- (BOOL)textView:(NSTextView*)editor doCommandBySelector:(SEL)command {
    if (command == @selector(cancelOperation:)) {
        [self restore];
        return YES;
    }
    if (command == @selector(insertTab:) || command == @selector(insertBacktab:)) {
        if (command == @selector(insertTab:)) {
            [self.window selectNextKeyView:editor];
        } else {
            [self.window selectPreviousKeyView:editor];
        }
        return YES;
    }
    return NO;
}

- (void)restore {
    dirty = invalid = NO;
    [controller refreshRow:self];
}

@end

@implementation TerminalSettingsSnippetsRow

- (void)dealloc {
    [self restoreTextEditor];
    [snippets release];
    [super dealloc];
}

- (void)build:(SettingValue)type {
    kind = type.kind;
    title = label(self, @"Snippets", [NSFont systemFontOfSize:13 weight:NSFontWeightMedium], NSColor.labelColor);
    title.toolTip = @"snippet — Named commands in the command palette";
    summary = label(self, @"Named commands for ⌘K. Saving never runs a command.", [NSFont systemFontOfSize:11.5], NSColor.secondaryLabelColor);
    summary.maximumNumberOfLines = 2;
    summary.cell.usesSingleLineMode = NO;
    summary.lineBreakMode = NSLineBreakByWordWrapping;
    note = label(self, @"", [NSFont systemFontOfSize:11], NSColor.secondaryLabelColor);
    note.maximumNumberOfLines = 3;
    note.cell.usesSingleLineMode = NO;
    note.lineBreakMode = NSLineBreakByWordWrapping;

    tableBox = [[[NSScrollView alloc] initWithFrame:NSZeroRect] autorelease];
    tableBox.borderType = NSBezelBorder;
    tableBox.hasVerticalScroller = YES;
    table = [[[NSTableView alloc] initWithFrame:NSZeroRect] autorelease];
    table.style = NSTableViewStylePlain;
    table.rowHeight = 28;
    table.usesAlternatingRowBackgroundColors = YES;
    table.allowsMultipleSelection = NO;
    table.backgroundColor = NSColor.controlBackgroundColor;
    table.dataSource = self;
    table.delegate = self;
    table.target = self;
    table.doubleAction = @selector(beginEditing:);
    for (NSString* name in @[@"Name", @"Command"]) {
        NSTableColumn* column = [[[NSTableColumn alloc] initWithIdentifier:name] autorelease];
        column.title = name;
        column.editable = NO;
        column.resizingMask = NSTableColumnAutoresizingMask;
        [table addTableColumn:column];
    }
    describe(table, @"Snippets", @"Choose a snippet with the arrow keys, then use Edit or Delete. Save or Cancel an edit before choosing another snippet.");
    tableBox.documentView = table;
    [self addSubview:tableBox];
    noSnippets = label(self, @"No snippets yet. Choose Add to create one.", [NSFont systemFontOfSize:12], NSColor.secondaryLabelColor);
    noSnippets.alignment = NSTextAlignmentCenter;
    noSnippets.maximumNumberOfLines = 2;
    noSnippets.cell.usesSingleLineMode = NO;
    noSnippets.lineBreakMode = NSLineBreakByWordWrapping;

    add = [NSButton buttonWithTitle:@"Add…" target:self action:@selector(beginEditing:)];
    edit = [NSButton buttonWithTitle:@"Edit…" target:self action:@selector(beginEditing:)];
    remove = [NSButton buttonWithTitle:@"Delete…" target:controller action:@selector(deleteSnippet:)];
    save = [NSButton buttonWithTitle:@"Save" target:self action:@selector(finishEditing:)];
    cancel = [NSButton buttonWithTitle:@"Cancel" target:self action:@selector(cancelEditing:)];
    save.keyEquivalent = @"\r";
    cancel.keyEquivalent = @"\x1b";
    for (NSButton* button in @[add, edit, remove, save, cancel]) {
        button.bezelStyle = NSBezelStyleRounded;
        button.focusRingType = NSFocusRingTypeExterior;
        [self addSubview:button];
    }
    describe(add, @"Add snippet", @"Create a named command without running it");
    describe(edit, @"Edit snippet", @"Edit the selected snippet");
    describe(remove, @"Delete snippet", @"Ask before deleting the selected snippet");
    describe(save, @"Save snippet", @"Save without running the command. Return or Command-Return to save.");
    describe(cancel, @"Cancel snippet edit", @"Discard this edit without changing the configuration. Escape to cancel.");

    nameLabel = label(self, @"Name", [NSFont systemFontOfSize:12 weight:NSFontWeightMedium], NSColor.labelColor);
    commandLabel = label(self, @"Command", [NSFont systemFontOfSize:12 weight:NSFontWeightMedium], NSColor.labelColor);
    field = [NSTextField textFieldWithString:@""];
    commandField = [NSTextField textFieldWithString:@""];
    for (NSTextField* input in @[field, commandField]) {
        input.delegate = self;
        input.target = self;
        input.action = @selector(finishEditing:);
        input.cell.sendsActionOnEndEditing = NO;
        input.cell.usesSingleLineMode = YES;
        input.cell.scrollable = YES;
        input.cell.allowsUndo = YES;
        input.bezelStyle = NSTextFieldRoundedBezel;
        input.focusRingType = NSFocusRingTypeExterior;
        [self addSubview:input];
    }
    field.font = [NSFont systemFontOfSize:13];
    commandField.font = [NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular];
    describe(field, @"Snippet name", @"Required. No equals sign or ASCII control characters.");
    describe(commandField, @"Snippet command", @"A nonempty single-line command. Tabs are allowed. Saving does not run it.");
}

- (BOOL)matchesOptions {
    const auto& current = controller->composer->opts->snippets;
    if (current.length() != snippets.count) {
        return NO;
    }
    for (NSUInteger i = 0; i < snippets.count; ++i) {
        if (current[i].name != utf8(snippets[i][0]) || current[i].command != utf8(snippets[i][1])) {
            return NO;
        }
    }
    return YES;
}

- (void)updateButtons {
    const BOOL draft = dirty || invalid;
    const BOOL selected = table.selectedRow >= 0;
    add.enabled = editable && !draft;
    edit.enabled = remove.enabled = add.enabled && selected;
    save.enabled = editable && draft;
    cancel.enabled = draft;
    nameLabel.hidden = field.hidden = commandLabel.hidden = commandField.hidden = save.hidden = cancel.hidden = !draft;
}

- (void)showValue:(StringView)value readOnly:(StringView)reason locked:(BOOL)locked restart:(BOOL)restart {
    const BOOL draft = dirty || invalid;
    if (!draft) {
        [field abortEditing];
        [commandField abortEditing];
        field.stringValue = commandField.stringValue = @"";
        NSMutableArray* current = [NSMutableArray arrayWithCapacity:controller->composer->opts->snippets.length()];
        for (const auto& snippet : controller->composer->opts->snippets) {
            [current addObject:@[text(snippet.name), text(snippet.command)]];
        }
        [snippets release];
        snippets = [current copy];
        const NSInteger selected = table.selectedRow;
        [table reloadData];
        if (selected >= 0 && snippets.count) {
            [table selectRowIndexes:[NSIndexSet indexSetWithIndex:min<NSUInteger>((NSUInteger)selected, snippets.count - 1)] byExtendingSelection:NO];
        }
    }
    const BOOL stale = ![self matchesOptions];
    if (draft && stale) {
        invalid = YES;
        note.stringValue = note.toolTip = @"Snippets changed. Cancel this edit and try again.";
    }
    // Legacy names can contain newlines; the existing list writer cannot
    // round-trip those as individual entries. Never split a neighbour apart.
    for (const auto& snippet : controller->composer->opts->snippets) {
        if (snippet.name.memChr('\n') || snippet.name.memChr('\r')) {
            reason = u8"Edit this multiline list in the config file";
            break;
        }
    }
    if (!draft && stale) {
        reason = u8"Edit snippets with invalid UTF-8 in the config file";
    }
    if (!invalid) {
        note.stringValue = note.toolTip = text(reason);
    }
    note.hidden = note.stringValue.length == 0;
    note.textColor = invalid ? NSColor.systemRedColor : NSColor.secondaryLabelColor;
    editable = !locked && reason.empty() && !stale;
    noSnippets.hidden = snippets.count != 0;
    [self updateButtons];
}

- (NSInteger)numberOfRowsInTableView:(NSTableView*)tableView {
    return snippets.count;
}

- (NSView*)tableView:(NSTableView*)tableView viewForTableColumn:(NSTableColumn*)column row:(NSInteger)index {
    NSTableCellView* cell = [tableView makeViewWithIdentifier:column.identifier owner:self];
    if (!cell) {
        cell = [[[NSTableCellView alloc] initWithFrame:NSMakeRect(0, 0, column.width, tableView.rowHeight)] autorelease];
        cell.identifier = column.identifier;
        cell.textField = label(cell, @"", [column.identifier isEqualToString:@"Command"]
            ? [NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular] : [NSFont systemFontOfSize:12], NSColor.labelColor);
        cell.textField.frame = NSMakeRect(6, 5, max<CGFloat>(0, column.width - 12), 18);
        cell.textField.autoresizingMask = NSViewWidthSizable;
    }
    NSString* value = snippets[(NSUInteger)index][[column.identifier isEqualToString:@"Name"] ? 0 : 1];
    cell.textField.stringValue = value;
    cell.textField.toolTip = value;
    return cell;
}

- (BOOL)selectionShouldChangeInTableView:(NSTableView*)tableView {
    return !dirty && !invalid;
}

- (void)tableViewSelectionDidChange:(NSNotification*)notification {
    [self updateButtons];
    if (!controller->busy && controller->shown) {
        [controller arrange];
    }
}

- (void)beginEditing:(id)sender {
    if (controller->busy || !controller->shown || !editable || dirty || invalid) {
        return;
    }
    editingIndex = sender == add ? -1 : table.selectedRow;
    if (sender != add && editingIndex < 0) {
        return;
    }
    field.stringValue = editingIndex < 0 ? @"" : snippets[(NSUInteger)editingIndex][0];
    commandField.stringValue = editingIndex < 0 ? @"" : snippets[(NSUInteger)editingIndex][1];
    dirty = YES;
    [controller refreshRow:self];
    [field scrollRectToVisible:field.bounds];
    [self.window makeFirstResponder:field];
    [field selectText:self];
}

- (NSString*)valueReplacingAtIndex:(NSInteger)index with:(NSString*)entry {
    StringBuilder value;
    for (NSUInteger i = 0; i < snippets.count; ++i) {
        if ((NSInteger)i == index && !entry) {
            continue;
        }
        if (!value.empty()) {
            value << StringView(u8"\n");
        }
        if ((NSInteger)i == index) {
            value << utf8(entry);
        } else {
            value << utf8(snippets[i][0]) << StringView(u8"=") << utf8(snippets[i][1]);
        }
    }
    if (index < 0 && entry) {
        if (!value.empty()) {
            value << StringView(u8"\n");
        }
        value << utf8(entry);
    }
    return text(value);
}

- (void)finishEditing:(id)sender {
    if (controller->busy || !controller->shown || !save.enabled || (!dirty && !invalid)) {
        return;
    }
    NSString* name = field.currentEditor.string ?: field.stringValue;
    NSString* command = commandField.currentEditor.string ?: commandField.stringValue;
    NSString* problem = nil;
    if (!name.UTF8String || !command.UTF8String) {
        problem = @"Enter valid UTF-8 text.";
    } else if (utf8(name).stripSpace().empty()) {
        problem = @"Name: Enter a name.";
    } else {
        for (const u8 byte : utf8(name)) {
            if (byte == '=' || byte < 0x20 || byte == 0x7f) {
                problem = @"Name: No equals sign or ASCII control characters.";
                break;
            }
        }
    }
    NSString* entry = [NSString stringWithFormat:@"%@=%@", name, command];
    StringView parsedName, parsedCommand;
    if (!problem && !parseSnippet(utf8(entry), parsedName, parsedCommand)) {
        problem = @"Command: Enter a nonempty single-line command without control characters (tabs are allowed).";
    }
    if (problem) {
        [controller error:problem row:self typed:YES];
        return;
    }
    [controller submit:self value:[self valueReplacingAtIndex:editingIndex with:entry] typed:YES];
}

- (void)controlTextDidBeginEditing:(NSNotification*)notification {
    textEditor = [(NSTextView*)((NSTextField*)notification.object).currentEditor retain];
    editorOptions = (textEditor.automaticQuoteSubstitutionEnabled ? 1u : 0u) |
        (textEditor.automaticDashSubstitutionEnabled ? 2u : 0u) |
        (textEditor.automaticTextReplacementEnabled ? 4u : 0u) |
        (textEditor.automaticSpellingCorrectionEnabled ? 8u : 0u) |
        (textEditor.smartInsertDeleteEnabled ? 16u : 0u);
    textEditor.automaticQuoteSubstitutionEnabled = NO;
    textEditor.automaticDashSubstitutionEnabled = NO;
    textEditor.automaticTextReplacementEnabled = NO;
    textEditor.automaticSpellingCorrectionEnabled = NO;
    textEditor.smartInsertDeleteEnabled = NO;
}

- (void)restoreTextEditor {
    // The field editor is shared with the other Settings controls.
    textEditor.automaticQuoteSubstitutionEnabled = (editorOptions & 1u) != 0;
    textEditor.automaticDashSubstitutionEnabled = (editorOptions & 2u) != 0;
    textEditor.automaticTextReplacementEnabled = (editorOptions & 4u) != 0;
    textEditor.automaticSpellingCorrectionEnabled = (editorOptions & 8u) != 0;
    textEditor.smartInsertDeleteEnabled = (editorOptions & 16u) != 0;
    [textEditor release];
    textEditor = nil;
}

// Unlike ordinary Settings fields, this editor commits only through Save.
- (void)controlTextDidEndEditing:(NSNotification*)notification {
    [self restoreTextEditor];
}

- (void)cancelEditing:(id)sender {
    [self restore];
}

- (void)restore {
    [field abortEditing];
    [commandField abortEditing];
    [super restore];
    if (!self.hidden) {
        [self.window makeFirstResponder:table];
    }
}

- (CGFloat)placeAt:(CGFloat)y x:(CGFloat)x width:(CGFloat)width showSeparator:(BOOL)showSeparator {
    const CGFloat left = 14;
    const CGFloat W = width - left * 2;
    title.frame = NSMakeRect(left, 12, W, 18);
    summary.frame = NSMakeRect(left, 36, W, 32);
    const CGFloat tableH = min<CGFloat>(226, max<CGFloat>(114, (snippets.count + 1) * 28 + 2));
    tableBox.frame = NSMakeRect(left, 76, W, tableH);
    table.tableColumns[0].width = max<CGFloat>(88, floor(tableBox.contentSize.width * 0.32));
    table.tableColumns[1].width = max<CGFloat>(88, tableBox.contentSize.width - table.tableColumns[0].width);
    noSnippets.frame = NSMakeRect(left + 8, 76 + floor(tableH / 2), W - 16, 32);
    CGFloat top = 76 + tableH + 8;
    add.frame = NSMakeRect(left, top, 76, 28);
    edit.frame = NSMakeRect(left + 82, top, 76, 28);
    remove.frame = NSMakeRect(left + 164, top, 88, 28);
    top += 36;
    if (!note.hidden) {
        const CGFloat H = ceil([note.cell cellSizeForBounds:NSMakeRect(0, 0, W, CGFLOAT_MAX)].height);
        note.frame = NSMakeRect(left, top, W, H);
        top += H + 8;
    }
    if (dirty || invalid) {
        nameLabel.frame = NSMakeRect(left, top, W, 18);
        field.frame = NSMakeRect(left, top + 22, W, 26);
        commandLabel.frame = NSMakeRect(left, top + 58, W, 18);
        commandField.frame = NSMakeRect(left, top + 80, W, 26);
        save.frame = NSMakeRect(width - left - 164, top + 118, 78, 28);
        cancel.frame = NSMakeRect(width - left - 80, top + 118, 80, 28);
        top += 154;
    }
    self.frame = NSMakeRect(x, y, width, top + 4);
    return y + self.frame.size.height;
}

@end

@implementation TerminalSettingsController

- (void)invalidate {
    shown = NO;
    busy = YES;
    composer = nullptr;
    if (rootView) {
        rootView->controller = nil;
    }
    [NSWorkspace.sharedWorkspace.notificationCenter removeObserver:self];
    window.delegate = nil;
    sidebar.delegate = nil;
    sidebar.dataSource = nil;
    search.delegate = nil;
    sidebar.target = search.target = reload.target = nil;
    if (window.attachedSheet) {
        [window endSheet:window.attachedSheet returnCode:NSModalResponseCancel];
    }
    for (TerminalSettingsRow* row in rows) {
        row->field.delegate = nil;
        row->list.delegate = nil;
        row->field.target = row->choice.target = row->reset.target = row->fontButton.target = nil;
        if ([row isKindOfClass:TerminalSettingsSnippetsRow.class]) {
            TerminalSettingsSnippetsRow* snippets = (TerminalSettingsSnippetsRow*)row;
            snippets->table.delegate = nil;
            snippets->table.dataSource = nil;
            snippets->table.target = nil;
            snippets->commandField.delegate = nil;
            snippets->commandField.target = nil;
            snippets->add.target = snippets->edit.target = snippets->remove.target = snippets->save.target = snippets->cancel.target = nil;
        }
        [row deactivateColor];
        [row closeFontPopover];
    }
    [window close];
}

- (void)dealloc {
    [window release];
    [sections release];
    [cards release];
    [rows release];
    [expectedPath release];
    [leftText release];
    [leftDim release];
    [panelText release];
    [panelDim release];
    [tabFill release];
    [tabHover release];
    [tabText release];
    [super dealloc];
}

- (void)buildWindow {
    window = [[TerminalSettingsWindow alloc] initWithContentRect:NSMakeRect(0, 0, 800, 600)
                                                      styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable | NSWindowStyleMaskFullSizeContentView
                                                        backing:NSBackingStoreBuffered defer:NO];
    window.title = @"Settings";
    window.accessibilityLabel = @"Settings";
    window.titleVisibility = NSWindowTitleHidden;
    window.titlebarAppearsTransparent = YES;
    if (@available(macOS 11.0, *)) {
        window.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
    }
    window.contentMinSize = NSMakeSize(620, 420);
    window.opaque = NO;
    window.backgroundColor = NSColor.clearColor;
    window.appearance = nil;
    window.releasedWhenClosed = NO;
    window.tabbingMode = NSWindowTabbingModeDisallowed;
    window.autorecalculatesKeyViewLoop = NO;
    [window center];

    rootView = [[[TerminalSettingsRootView alloc] initWithFrame:window.contentView.bounds] autorelease];
    rootView->controller = self;
    rootView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    window.contentView = rootView;
    NSView* content = rootView;

    // Two neutral Liquid Glass layers matching the terminal's floating panel
    // layout: full-window glass, a masked sidebar tint with the floating panel
    // cut out (plus shadow and hairline border), the panel's own glass, then
    // the interactive content views on top.
    NSView* const frameView = content.superview;
    windowGlass = settingsGlass(NSZeroRect, kWindowRadius, YES);
    surface = [[[NSView alloc] initWithFrame:NSZeroRect] autorelease];
    surface.wantsLayer = YES;
    hole = [CAShapeLayer layer];
    hole.fillRule = kCAFillRuleEvenOdd;
    surface.layer.mask = hole;
    shadow = [CALayer layer];
    shadow.shadowColor = NSColor.blackColor.CGColor;
    shadow.shadowOpacity = 0.20f;
    shadow.shadowRadius = 10;
    shadow.shadowOffset = CGSizeMake(-4, 0);
    [surface.layer addSublayer:shadow];
    edge = [CAShapeLayer layer];
    edge.fillColor = nil;
    // Twice the hairline: the hole takes the inner half.
    edge.lineWidth = 2;
    [surface.layer addSublayer:edge];
    panelGlass = settingsGlass(NSZeroRect, kPanelRadius, NO);
    if (frameView) {
        [frameView addSubview:windowGlass positioned:NSWindowBelow relativeTo:content];
        [frameView addSubview:surface positioned:NSWindowBelow relativeTo:content];
        [frameView addSubview:panelGlass positioned:NSWindowBelow relativeTo:content];
    } else {
        [content addSubview:windowGlass];
        [content addSubview:surface];
        [content addSubview:panelGlass];
    }

    leftGroup = [[[NSView alloc] initWithFrame:NSZeroRect] autorelease];
    [content addSubview:leftGroup];
    panel = [[[NSView alloc] initWithFrame:NSZeroRect] autorelease];
    panel.wantsLayer = YES;
    panel.layer.cornerRadius = kPanelRadius;
    panel.layer.masksToBounds = YES;
    [content addSubview:panel];

    search = [[[NSSearchField alloc] initWithFrame:NSZeroRect] autorelease];
    search.placeholderString = @"Search Settings";
    search.accessibilityLabel = search.placeholderString;
    search.cell.allowsUndo = YES;
    search.delegate = self;
    search.sendsWholeSearchString = YES;
    search.target = self;
    search.action = @selector(filter:);
    [leftGroup addSubview:search];
    window.initialFirstResponder = search;

    categories = [[[NSScrollView alloc] initWithFrame:NSZeroRect] autorelease];
    categories.hasVerticalScroller = YES;
    categories.drawsBackground = NO;
    categories.automaticallyAdjustsContentInsets = NO;
    categories.contentView.drawsBackground = NO;
    sidebar = [[[TerminalSettingsSidebar alloc] initWithFrame:NSZeroRect] autorelease];
    sidebar.headerView = nil;
    sidebar.style = NSTableViewStylePlain;
    sidebar.intercellSpacing = NSZeroSize;
    sidebar.rowHeight = 34;
    sidebar.backgroundColor = NSColor.clearColor;
    sidebar.selectionHighlightStyle = NSTableViewSelectionHighlightStyleRegular;
    sidebar.allowsEmptySelection = NO;
    sidebar.accessibilityLabel = @"Settings categories";
    NSTableColumn* column = [[[NSTableColumn alloc] initWithIdentifier:@"Category"] autorelease];
    column.resizingMask = NSTableColumnAutoresizingMask;
    [sidebar addTableColumn:column];
    categories.documentView = sidebar;
    [leftGroup addSubview:categories];

    scroll = [[[NSScrollView alloc] initWithFrame:NSZeroRect] autorelease];
    scroll.hasVerticalScroller = YES;
    scroll.drawsBackground = NO;
    scroll.automaticallyAdjustsContentInsets = NO;
    scroll.contentView.drawsBackground = NO;
    document = [[[TerminalSettingsDocument alloc] initWithFrame:scroll.bounds] autorelease];
    scroll.documentView = document;
    [panel addSubview:scroll];

    empty = label(document, @"No matching settings", [NSFont systemFontOfSize:14 weight:NSFontWeightMedium], NSColor.secondaryLabelColor);
    empty.alignment = NSTextAlignmentCenter;

    footerRule = [[[NSView alloc] initWithFrame:NSZeroRect] autorelease];
    footerRule.wantsLayer = YES;
    [leftGroup addSubview:footerRule];

    pathIcon = [[[NSImageView alloc] initWithFrame:NSZeroRect] autorelease];
    if (@available(macOS 11.0, *)) {
        pathIcon.image = [[NSImage imageWithSystemSymbolName:@"doc.text" accessibilityDescription:nil]
            imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:12 weight:NSFontWeightRegular]];
    }
    pathIcon.imageScaling = NSImageScaleProportionallyDown;
    pathIcon.cell.accessibilityElement = NO;
    [leftGroup addSubview:pathIcon];

    path = [[[TerminalSettingsPathField alloc] initWithFrame:NSZeroRect] autorelease];
    path.stringValue = @"";
    path.font = [NSFont systemFontOfSize:11];
    path.textColor = NSColor.secondaryLabelColor;
    path.editable = NO;
    path.selectable = NO;
    path.bordered = NO;
    path.drawsBackground = NO;
    path.lineBreakMode = NSLineBreakByTruncatingMiddle;
    path.accessibilityLabel = @"Config file";
    [leftGroup addSubview:path];

    statusBanner = [[[NSView alloc] initWithFrame:NSZeroRect] autorelease];
    statusBanner.wantsLayer = YES;
    statusBanner.layer.cornerRadius = 7;
    statusBanner.layer.borderWidth = 1;
    statusBanner.hidden = YES;
    [leftGroup addSubview:statusBanner];

    status = label(statusBanner, @"", [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium], NSColor.labelColor);
    status.maximumNumberOfLines = 4;
    status.cell.usesSingleLineMode = NO;
    status.lineBreakMode = NSLineBreakByWordWrapping;
    status.cell.truncatesLastVisibleLine = YES;
    status.hidden = YES;

    reload = [NSButton buttonWithTitle:@"Reload" target:self action:@selector(reloadSettings:)];
    reload.bezelStyle = NSBezelStyleRounded;
    reload.controlSize = NSControlSizeSmall;
    reload.toolTip = @"Read the config file again and discard pending edits";
    reload.accessibilityHelp = reload.toolTip;
    reload.hidden = YES;
    [leftGroup addSubview:reload];

    [NSWorkspace.sharedWorkspace.notificationCenter addObserver:self selector:@selector(displayOptionsChanged:)
                                                         name:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification object:nil];

    Vector<SettingInfo> all;
    collectSettings(all);
    rows = [[NSMutableArray alloc] initWithCapacity:all.length()];
    sections = [NSMutableArray new];
    cards = [NSMutableArray new];
    NSMutableDictionary<NSString*, TerminalSettingsRow*>* available = [NSMutableDictionary dictionaryWithCapacity:all.length()];
    for (const SettingInfo& info : all) {
        Class rowClass = info.key == u8"snippet" ? TerminalSettingsSnippetsRow.class : TerminalSettingsRow.class;
        TerminalSettingsRow* row = [[[rowClass alloc] initWithFrame:NSZeroRect] autorelease];
        row->info = info;
        row->controller = self;
        available[text(info.key)] = row;
    }
    const auto add = [&](NSString* section, TerminalSettingsRow* row) {
        if (!row || row.superview) {
            return;
        }
        if (![sections.lastObject.stringValue isEqualToString:section]) {
            TerminalSettingsCard* card = [[[TerminalSettingsCard alloc] initWithFrame:NSZeroRect] autorelease];
            card.wantsLayer = YES;
            card.layer.cornerRadius = 10;
            card.layer.borderWidth = 1;
            card.hidden = YES;
            [document addSubview:card];
            [cards addObject:card];
            [sections addObject:label(document, section, [NSFont systemFontOfSize:18 weight:NSFontWeightSemibold], NSColor.labelColor)];
        }
        row->section = sections.count - 1;
        row.hidden = row->section != 0;
        [rows addObject:row];
        [document addSubview:row];
    };
    for (size_t i = 0; i < settingRowCount; ++i) {
        add(text(settingRows[i].section), available[text(settingRows[i].key)]);
    }
    for (const SettingInfo& info : all) {
        add(@"Other", available[text(info.key)]);
    }
    sidebar.dataSource = self;
    sidebar.delegate = self;
    sidebar.target = self;
    sidebar.action = @selector(selectCategory:);
    [sidebar reloadData];
    [sidebar selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
    [self layoutChrome];
    window.delegate = self;
}

- (NSInteger)numberOfRowsInTableView:(NSTableView*)tableView {
    return sections.count;
}

- (NSView*)tableView:(NSTableView*)tableView viewForTableColumn:(NSTableColumn*)column row:(NSInteger)row {
    static NSString* const identifier = @"SettingsCategory";
    TerminalSettingsSidebarCell* cell = [tableView makeViewWithIdentifier:identifier owner:self];
    if (!cell) {
        cell = [[[TerminalSettingsSidebarCell alloc] initWithFrame:NSMakeRect(0, 0, tableView.bounds.size.width, tableView.rowHeight)] autorelease];
        cell.identifier = identifier;
        NSImageView* icon = [[[NSImageView alloc] initWithFrame:NSZeroRect] autorelease];
        icon.imageScaling = NSImageScaleProportionallyDown;
        cell.imageView = icon;
        [cell addSubview:icon];
        NSTextField* field = [NSTextField labelWithString:@""];
        field.lineBreakMode = NSLineBreakByTruncatingTail;
        cell.textField = field;
        [cell addSubview:field];
    }
    cell.textField.stringValue = sections[row].stringValue;
    NSImage* image = nil;
    if (@available(macOS 11.0, *)) {
        image = [[NSImage imageWithSystemSymbolName:settingsSectionSymbol(sections[row].stringValue) accessibilityDescription:nil]
            imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:13.5 weight:NSFontWeightMedium]];
    }
    cell.imageView.image = image;
    cell.imageView.hidden = image == nil;
    cell.imageView.cell.accessibilityElement = NO;
    [self styleTabCell:cell row:row];
    [cell setNeedsLayout:YES];
    return cell;
}

- (NSTableRowView*)tableView:(NSTableView*)tableView rowViewForRow:(NSInteger)row {
    TerminalSettingsTabRow* view = [[[TerminalSettingsTabRow alloc] initWithFrame:NSZeroRect] autorelease];
    view.fill = tabFill;
    view.hoverFill = tabHover;
    return view;
}

- (void)styleTabCell:(NSTableCellView*)cell row:(NSInteger)row {
    const BOOL selected = row == sidebar.selectedRow;
    cell.textField.font = [NSFont systemFontOfSize:13 weight:selected ? NSFontWeightSemibold : NSFontWeightRegular];
    cell.textField.textColor = selected ? tabText : leftText;
    cell.imageView.contentTintColor = selected ? tabText : leftDim;
}

- (void)restyleTabs {
    [sidebar enumerateAvailableRowViewsUsingBlock:^(NSTableRowView* view, NSInteger row) {
        TerminalSettingsTabRow* tab = (TerminalSettingsTabRow*)view;
        tab.fill = tabFill;
        tab.hoverFill = tabHover;
        [self styleTabCell:(NSTableCellView*)[view viewAtColumn:0] row:row];
        view.needsDisplay = YES;
    }];
}

- (void)tableViewSelectionDidChange:(NSNotification*)notification {
    if (shown) {
        [self restyleTabs];
        [self selectCategory:sidebar];
    }
}

- (void)selectCategory:(id)sender {
    if (search.currentEditor.string.length || search.stringValue.length) {
        search.currentEditor.string = @"";
        search.stringValue = @"";
    }
    [self filter:sidebar];
}

- (void)findSettings {
    [window makeFirstResponder:search];
    [search selectText:self];
}

- (BOOL)control:(NSControl*)control textView:(NSTextView*)editor doCommandBySelector:(SEL)command {
    if (command == @selector(insertTab:)) {
        return [window makeFirstResponder:sidebar];
    }
    return NO;
}

- (void)controlTextDidChange:(NSNotification*)notification {
    // The field editor owns the new text before the cell commits it.
    [self filter:search];
}

- (void)filter:(id)sender {
    NSString* query = search.currentEditor.string ?: search.stringValue;
    BOOL changed = NO;
    for (TerminalSettingsRow* row in rows) {
        const BOOL hide = query.length ? ![row->title.stringValue localizedCaseInsensitiveContainsString:query] &&
                                         ![row->title.toolTip localizedCaseInsensitiveContainsString:query]
                                       : row->section != sidebar.selectedRow;
        if (row.hidden != hide) {
            row.hidden = hide;
            changed = YES;
            if (hide) {
                [row deactivateColor];
                [row closeFontPopover];
            }
        }
    }
    if (changed) {
        [self arrange];
        [document scrollPoint:NSZeroPoint];
    }
}

- (void)windowDidResize:(NSNotification*)notification {
    [self layoutChrome];
    [self arrange];
}

// The first layout runs before the window is on screen, when
// contentLayoutRect is still zero; once the window becomes key the real
// title bar height is known and the chrome settles into it.
- (void)windowDidBecomeKey:(NSNotification*)notification {
    [self applyTheme];
    [self layoutChrome];
    [self arrange];
}

- (void)windowDidResignKey:(NSNotification*)notification {
    [self applyTheme];
    [sidebar enumerateAvailableRowViewsUsingBlock:^(NSTableRowView* view, NSInteger row) {
        [(TerminalSettingsTabRow*)view clearHover];
    }];
    for (TerminalSettingsRow* row in rows) {
        [row->reset clearHover];
    }
}

// All geometry in points from the content view's bounds; the system
// title bar's height is read from contentLayoutRect, never assumed.
- (void)layoutChrome {
    if (!window) {
        return;
    }
    NSView* const content = window.contentView;
    const CGFloat W = content.bounds.size.width;
    const CGFloat H = content.bounds.size.height;
    const CGFloat S = min<CGFloat>(kSidebarWidth, max<CGFloat>(180, W - 560));
    const CGFloat gap = kPanelGap;
    const CGFloat radius = kPanelRadius;
    const NSRect panelFrame = NSMakeRect(S, gap, W - S - gap, H - 2 * gap);
    const CGFloat layoutMaxY = NSMaxY(window.contentLayoutRect);
    const CGFloat underTitle = layoutMaxY > 0 ? H - layoutMaxY : kHeaderHeight;

    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    leftGroup.frame = NSMakeRect(0, 0, S, H);
    panel.frame = panelFrame;
    scroll.frame = panel.bounds;

    const CGFloat searchTop = max<CGFloat>(kListTop + 2, underTitle + 8);
    search.frame = NSMakeRect(12, H - searchTop - 28, S - 24, 28);

    footerRule.frame = NSMakeRect(12, 36, S - 24, 1);
    footerRule.hidden = path.hidden;
    pathIcon.frame = NSMakeRect(14, 11.5, 13, 13);
    path.frame = NSMakeRect(33, 10, S - 45, 16);

    CGFloat statusBoxH = 0;
    const CGFloat bannerPadX = 9;
    const CGFloat bannerPadY = 6;
    if (!status.hidden) {
        const CGFloat textW = max<CGFloat>(40, S - 24 - bannerPadX * 2);
        const NSSize fit = [status.cell cellSizeForBounds:NSMakeRect(0, 0, textW, CGFLOAT_MAX)];
        const CGFloat textH = min<CGFloat>(64, max<CGFloat>(15, ceil(fit.height)));
        statusBoxH = textH + bannerPadY * 2;
        const CGFloat bannerY = reload.hidden ? 44 : 74;
        statusBanner.frame = NSMakeRect(12, bannerY, S - 24, statusBoxH);
        status.frame = NSMakeRect(bannerPadX, bannerPadY, textW, textH);
        statusBanner.hidden = NO;
    } else {
        statusBanner.hidden = YES;
    }
    reload.frame = NSMakeRect(12, 44, 78, 24);

    const CGFloat blockTop = max<CGFloat>(reload.hidden ? 0 : NSMaxY(reload.frame),
                                          statusBanner.hidden ? 0 : NSMaxY(statusBanner.frame));
    const CGFloat listBottom = blockTop > 0 ? blockTop + 10 : 44;
    const CGFloat listTop = NSMinY(search.frame) - 10;
    categories.frame = NSMakeRect(0, listBottom, S, max<CGFloat>(0, listTop - listBottom));
    sidebar.tableColumns.firstObject.width = categories.contentSize.width;
    [sidebar setFrameSize:NSMakeSize(categories.contentSize.width, sidebar.frame.size.height)];

    NSView* const frameView = content.superview ?: content;
    const NSRect panelInFrame = [frameView convertRect:panelFrame fromView:content];
    windowGlass.frame = frameView.bounds;
    surface.frame = frameView.bounds;
    panelGlass.frame = panelInFrame;
    hole.frame = surface.layer.bounds;
    CGMutablePathRef holePath = CGPathCreateMutable();
    CGPathAddRect(holePath, nullptr, NSRectToCGRect(surface.bounds));
    CGPathAddRoundedRect(holePath, nullptr, NSRectToCGRect(panelInFrame), radius, radius);
    hole.path = holePath;
    CGPathRelease(holePath);
    CGPathRef rounded = CGPathCreateWithRoundedRect(NSRectToCGRect(panelInFrame), radius, radius, nullptr);
    shadow.frame = surface.layer.bounds;
    shadow.shadowPath = rounded;
    edge.frame = surface.layer.bounds;
    edge.path = rounded;
    CGPathRelease(rounded);
    [CATransaction commit];
}

// Neutral macOS Settings appearance: automatically follows system Light/Dark
// and accent color, independent of the terminal's own color scheme.
- (void)applyTheme {
    if (!shown || !window || !composer) {
        return;
    }
    NSAppearance* const effective = window.effectiveAppearance ?: NSApp.effectiveAppearance;
    const BOOL dark = [effective bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]] == NSAppearanceNameDarkAqua;
    const BOOL reduce = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency;
    const BOOL contrast = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldIncreaseContrast;
    const BOOL key = window.isKeyWindow;

    windowGlass.hidden = panelGlass.hidden = reduce;

    [effective performAsCurrentDrawingAppearance:^{
        NSColor* const sidebarCoat = dark
            ? [NSColor colorWithSRGBRed:0.11 green:0.11 blue:0.12 alpha:reduce ? 1.0 : 0.44]
            : [NSColor colorWithSRGBRed:0.95 green:0.95 blue:0.96 alpha:reduce ? 1.0 : 0.66];
        NSColor* const panelBg = dark
            ? [NSColor colorWithSRGBRed:0.12 green:0.12 blue:0.13 alpha:reduce ? 1.0 : 0.94]
            : [NSColor colorWithSRGBRed:0.961 green:0.961 blue:0.969 alpha:reduce ? 1.0 : 0.97];
        NSColor* const cardBg = dark
            ? [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:0.055]
            : NSColor.controlBackgroundColor;
        NSColor* const cardBorder = dark
            ? [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:contrast ? 0.25 : 0.09]
            : [NSColor colorWithSRGBRed:0.0 green:0.0 blue:0.0 alpha:contrast ? 0.25 : 0.08];
        NSColor* const inputBorder = dark
            ? [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:0.14]
            : [NSColor colorWithSRGBRed:0.0 green:0.0 blue:0.0 alpha:0.16];
        NSColor* const listBg = dark
            ? NSColor.textBackgroundColor
            : [NSColor colorWithSRGBRed:0.988 green:0.988 blue:0.992 alpha:1.0];
        NSColor* const rowDivider = dark
            ? [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:contrast ? 0.25 : 0.075]
            : [NSColor colorWithSRGBRed:0.0 green:0.0 blue:0.0 alpha:contrast ? 0.25 : 0.07];
        NSColor* const panelEdgeColor = dark
            ? [NSColor colorWithSRGBRed:1.0 green:1.0 blue:1.0 alpha:0.12]
            : [NSColor colorWithSRGBRed:0.0 green:0.0 blue:0.0 alpha:0.10];

        surface.layer.backgroundColor = sidebarCoat.CGColor;
        panel.layer.backgroundColor = panelBg.CGColor;
        edge.strokeColor = panelEdgeColor.CGColor;
        shadow.shadowOpacity = dark ? 0.28f : 0.10f;
        footerRule.layer.backgroundColor = rowDivider.CGColor;

        if (statusIsError) {
            statusBanner.layer.backgroundColor = [NSColor.systemRedColor colorWithAlphaComponent:dark ? 0.18 : 0.10].CGColor;
            statusBanner.layer.borderColor = [NSColor.systemRedColor colorWithAlphaComponent:dark ? 0.35 : 0.25].CGColor;
            status.textColor = NSColor.systemRedColor;
        } else {
            statusBanner.layer.backgroundColor = [NSColor.systemGreenColor colorWithAlphaComponent:dark ? 0.16 : 0.10].CGColor;
            statusBanner.layer.borderColor = [NSColor.systemGreenColor colorWithAlphaComponent:dark ? 0.30 : 0.22].CGColor;
            status.textColor = dark
                ? [NSColor colorWithSRGBRed:0.52 green:0.90 blue:0.62 alpha:1.0]
                : [NSColor colorWithSRGBRed:0.10 green:0.48 blue:0.20 alpha:1.0];
        }

        [leftText release];
        leftText = [NSColor.labelColor retain];
        [leftDim release];
        leftDim = [NSColor.secondaryLabelColor retain];
        [panelText release];
        panelText = [NSColor.labelColor retain];
        [panelDim release];
        panelDim = [NSColor.secondaryLabelColor retain];

        [tabFill release];
        tabFill = [(key ? NSColor.controlAccentColor : [NSColor.labelColor colorWithAlphaComponent:0.12]) retain];
        [tabHover release];
        tabHover = [[NSColor.labelColor colorWithAlphaComponent:0.07] retain];
        [tabText release];
        tabText = [(key ? NSColor.alternateSelectedControlTextColor : NSColor.labelColor) retain];

        path.textColor = leftDim;
        pathIcon.contentTintColor = leftDim;
        empty.textColor = panelDim;

        for (NSTextField* section in sections) {
            section.textColor = panelText;
        }
        for (TerminalSettingsCard* card in cards) {
            card.layer.backgroundColor = cardBg.CGColor;
            card.layer.borderColor = cardBorder.CGColor;
        }

        NSColor* const restartBg = [NSColor.systemOrangeColor colorWithAlphaComponent:dark ? 0.18 : 0.13];
        NSColor* const restartFg = dark
            ? [NSColor colorWithSRGBRed:1.0 green:0.74 blue:0.38 alpha:1.0]
            : [NSColor colorWithSRGBRed:0.68 green:0.38 blue:0.02 alpha:1.0];
        NSColor* const sessionBg = [NSColor.systemBlueColor colorWithAlphaComponent:dark ? 0.18 : 0.11];
        NSColor* const sessionFg = dark
            ? [NSColor colorWithSRGBRed:0.50 green:0.78 blue:1.0 alpha:1.0]
            : [NSColor colorWithSRGBRed:0.06 green:0.36 blue:0.72 alpha:1.0];
        NSColor* const resetRest = contrast ? NSColor.secondaryLabelColor : NSColor.tertiaryLabelColor;
        NSColor* const resetHover = NSColor.labelColor;
        NSColor* const resetHoverBg = [NSColor.labelColor colorWithAlphaComponent:0.08];

        for (TerminalSettingsRow* row in rows) {
            row->title.textColor = panelText;
            row->summary.textColor = panelDim;
            row->note.textColor = row->invalid ? NSColor.systemRedColor : panelDim;
            row->separator.layer.backgroundColor = rowDivider.CGColor;
            if (!row->timing.hidden) {
                const BOOL isRestart = [row->timing.stringValue isEqualToString:@"Restart"];
                row->timing.pillColor = isRestart ? restartBg : sessionBg;
                row->timing.textColor = isRestart ? restartFg : sessionFg;
                row->timing.needsDisplay = YES;
            }
            row->reset.restTint = resetRest;
            row->reset.hoverTint = resetHover;
            row->reset.hoverBg = resetHoverBg;
            row->reset.contentTintColor = resetRest;
            if (row->field) {
                row->field.textColor = panelText;
            }
            if (row->list) {
                row->list.backgroundColor = listBg;
                row->list.textColor = panelText;
                row->list.insertionPointColor = panelText;
                row->listFrame.layer.backgroundColor = listBg.CGColor;
                row->listFrame.layer.borderColor = inputBorder.CGColor;
            }
        }
    }];
    [self restyleTabs];
}

- (void)displayOptionsChanged:(NSNotification*)notification {
    if (shown) {
        [self applyTheme];
    }
}

- (void)arrange {
    const CGFloat width = scroll.contentSize.width;
    const CGFloat padX = 20;
    const CGFloat cardW = max<CGFloat>(260, width - padX * 2);
    CGFloat y = 20;

    // Unlink the previous loop first. A filtered-out view can otherwise
    // remain a visible control's predecessor on reverse traversal.
    NSView* view = search;
    while (view.nextKeyView) {
        NSView* next = view.nextKeyView;
        view.nextKeyView = nil;
        view = next;
    }
    search.nextKeyView = sidebar;
    NSView* tail = sidebar;

    for (NSTextField* section in sections) {
        section.hidden = YES;
    }
    for (TerminalSettingsCard* card in cards) {
        card.hidden = YES;
    }

    // Track visible rows per section so each section gets one grouped card
    // and the last row in each card omits its bottom divider.
    NSMutableArray<TerminalSettingsRow*>* visible = [NSMutableArray arrayWithCapacity:rows.count];
    for (TerminalSettingsRow* row in rows) {
        if (!row.hidden) {
            [visible addObject:row];
        }
    }

    NSUInteger idx = 0;
    while (idx < visible.count) {
        const NSInteger sec = visible[idx]->section;
        NSUInteger end = idx;
        while (end < visible.count && visible[end]->section == sec) {
            ++end;
        }
        if (idx > 0) {
            y += 18;
        }
        NSTextField* heading = sections[sec];
        heading.hidden = NO;
        heading.frame = NSMakeRect(padX + 4, y, cardW - 8, 24);
        y += 32;

        const CGFloat cardTop = y;
        for (NSUInteger i = idx; i < end; ++i) {
            TerminalSettingsRow* row = visible[i];
            y = [row placeAt:y x:padX width:cardW showSeparator:(i + 1 < end)];
            const auto include = [&](NSView* control, BOOL enabled) {
                if (enabled) {
                    tail.nextKeyView = control;
                    tail = control;
                }
            };
            if ([row isKindOfClass:TerminalSettingsSnippetsRow.class]) {
                TerminalSettingsSnippetsRow* snippets = (TerminalSettingsSnippetsRow*)row;
                NSControl* controls[] = {snippets->table, snippets->add, snippets->edit, snippets->remove,
                    row->field, snippets->commandField, snippets->save, snippets->cancel};
                for (NSControl* control : controls) {
                    include(control, control.enabled && !control.hidden);
                }
            } else {
                include(row->field, row->field.enabled);
                include(row->fontButton, row->fontButton.enabled);
                include(row->list, row->list.editable);
                include(row->choice, row->choice.enabled);
                include(row->reset, row->reset.enabled);
            }
        }
        TerminalSettingsCard* card = cards[sec];
        card.hidden = NO;
        card.frame = NSMakeRect(padX, cardTop, cardW, y - cardTop);
        idx = end;
    }

    if (!reload.hidden) {
        tail.nextKeyView = reload;
        tail = reload;
    }
    tail.nextKeyView = search;
    empty.hidden = visible.count > 0;
    empty.frame = NSMakeRect(padX, 64, cardW, 24);
    [document setFrameSize:NSMakeSize(width, max(y + 20, scroll.contentSize.height))];
}

- (void)message:(NSString*)message error:(BOOL)error {
    saveFailed = NO;
    statusIsError = error;
    status.stringValue = message;
    status.toolTip = message;
    status.hidden = message.length == 0;
    reload.hidden = !locked;
    [self applyTheme];
    [self layoutChrome];
    if (error) {
        NSAccessibilityPostNotificationWithUserInfo(window, NSAccessibilityAnnouncementRequestedNotification,
            @{NSAccessibilityAnnouncementKey: message, NSAccessibilityPriorityKey: @(NSAccessibilityPriorityHigh)});
    }
}

- (TerminalSettingsRow*)draft {
    for (TerminalSettingsRow* row in rows) {
        if (row->dirty || row->invalid) {
            return row;
        }
    }
    return nil;
}

- (void)update:(TerminalSettingsRow*)row buffer:(StringBuilder&)value {
    const SettingValue type = settingValue(*composer->opts, row->info, value);
    if (!row->title) {
        [row build:type];
    }
    const BOOL restart = needsRestart(row->info.key) || (row->info.key == u8"backgroundOpacity" && startedOpaque && composer->opts->backgroundOpacity < 100);
    [row showValue:StringView(value) readOnly:settingReadOnlyReason(*composer, row->info) locked:locked restart:restart];
}

- (void)refreshRow:(TerminalSettingsRow*)row {
    if (busy) {
        return;
    }
    busy = YES;
    StringBuilder value;
    [self update:row buffer:value];
    if (!locked && ![self draft]) {
        [self message:@"" error:NO];
    }
    [self applyTheme];
    [self arrange];
    busy = NO;
}

// On open, reload only if the startup snapshot is out of date. On a
// publication (including our own save) the reload has already happened.
- (void)synchronize:(Update)update {
    busy = YES;
    queued = NO;
    StringBuilder buffer;
    Buffer bytes;
    bool present;
    NSString* problem = nil;
    NSString* const currentPath = composer->opts ? text(composer->opts->configPath) : @"";
    const BOOL preserve = update != Update::Reload && [self draft] != nil;
    if (!composer->config || !composer->opts) {
        problem = @"No config file path available";
    } else if (!readSettingsFile(composer->opts->configPath, bytes, present, buffer)) {
        problem = text(buffer);
    } else if (preserve && update != Update::Saved &&
               (existed != present || StringView(expectedFile) != StringView(bytes) || ![expectedPath isEqualToString:currentPath])) {
        problem = @"Config changed on disk";
    } else {
        const u64 hash = present ? StringView(bytes).hash64() : 0;
        const auto matches = [&] {
            return present == composer->opts->configFilePresent && (!present || hash == composer->opts->configFileHash);
        };
        if (update == Update::Reload || (update == Update::Open && !matches())) {
            const Options* previous = composer->opts;
            composer->config->reload();
            if (composer->opts == previous) {
                problem = @"Reload failed. Check the config file and its imports.";
            }
        }
        if (!problem && !matches()) {
            problem = @"Config changed on disk";
        }
        if (!problem) {
            expectedFile.xchg(bytes);
            existed = present;
            [expectedPath release];
            expectedPath = [currentPath retain];
        }
    }
    locked = problem != nil;
    if (composer->opts) {
        // The name on screen, the full path in the tooltip and AX: two
        // files of the same name in different directories are not one.
        path.stringValue = currentPath.lastPathComponent;
        path.toolTip = path.accessibilityValue = path.accessibilityHelp = currentPath;
        pathIcon.toolTip = currentPath;
        path.hidden = pathIcon.hidden = currentPath.length == 0;
        for (TerminalSettingsRow* row in rows) {
            if (update == Update::Reload && !problem) {
                row->dirty = row->invalid = NO;
            }
            [self update:row buffer:buffer];
        }
        [self applyTheme];
    }
    if (problem || !preserve || !reload.hidden) {
        [self message:problem ?: @"" error:locked];
    }
    [self arrange];
    busy = NO;
}

- (void)showSettings:(id)sender {
    if (!composer || !composer->opts) {
        return;
    }
    if (!window) {
        [self buildWindow];
    }
    shown = YES;
    if (!window.attachedSheet && !busy) {
        [self synchronize:Update::Open];
    }
    [window makeKeyAndOrderFront:sender];
}

- (void)published {
    if (queued && shown && !busy && !window.attachedSheet) {
        [self synchronize:Update::Published];
    }
}

- (void)reloadSettings:(id)sender {
    TerminalSettingsRow* draft = nil;
    for (TerminalSettingsRow* row in rows) {
        if ([row isKindOfClass:TerminalSettingsSnippetsRow.class] && (row->dirty || row->invalid)) {
            draft = row;
            break;
        }
    }
    if (draft) {
        NSAlert* alert = [[[NSAlert alloc] init] autorelease];
        alert.messageText = @"Discard this snippet edit and reload?";
        alert.informativeText = @"The unsaved name and command will be lost.";
        [alert addButtonWithTitle:@"Keep Editing"];
        NSButton* discard = [alert addButtonWithTitle:@"Discard and Reload"];
        if (@available(macOS 11.0, *)) {
            discard.hasDestructiveAction = YES;
        }
        [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse response) {
            if (!shown) {
                return;
            }
            closeAfterSheet = NO;
            if (response == NSAlertSecondButtonReturn) {
                draft->dirty = draft->invalid = NO;
                [self reloadSettings:sender];
            } else {
                [self published];
            }
        }];
        return;
    }
    busy = YES;
    [window makeFirstResponder:nil];
    [self synchronize:Update::Reload];
}

- (void)deleteSnippet:(NSButton*)sender {
    if (busy || !shown || window.attachedSheet || locked || !sender.enabled) {
        return;
    }
    TerminalSettingsSnippetsRow* row = (TerminalSettingsSnippetsRow*)sender.superview;
    const NSInteger index = row->table.selectedRow;
    if (index < 0) {
        return;
    }
    NSAlert* alert = [[[NSAlert alloc] init] autorelease];
    alert.messageText = @"Delete this snippet?";
    alert.informativeText = @"The selected snippet will be removed from the configuration. No command will run.";
    [alert addButtonWithTitle:@"Cancel"];
    NSButton* del = [alert addButtonWithTitle:@"Delete"];
    if (@available(macOS 11.0, *)) {
        del.hasDestructiveAction = YES;
    }
    [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse response) {
        // AppKit keeps the sheet attached during completion; submit must wait for detachment.
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!shown) {
                return;
            }
            const BOOL close = closeAfterSheet;
            closeAfterSheet = NO;
            if (response == NSAlertSecondButtonReturn) {
                [self submit:row value:[row valueReplacingAtIndex:index with:nil] typed:NO];
                if (close) {
                    [window performClose:self];
                }
            }
            [self published];
        });
    }];
}

- (void)error:(NSString*)message row:(TerminalSettingsRow*)row typed:(BOOL)typed {
    if (typed) {
        row->invalid = YES;
        row->note.stringValue = message;
        row->note.toolTip = message;
    }
    [self refreshRow:row];
    [self message:message error:YES];
    saveFailed = YES;
}

- (void)save:(TerminalSettingsRow*)row value:(NSString*)value typed:(BOOL)typed {
    // Imports can publish a different list without changing the root file.
    // An index is safe only while the list being edited still matches.
    if ([row isKindOfClass:TerminalSettingsSnippetsRow.class] && ![(TerminalSettingsSnippetsRow*)row matchesOptions]) {
        [self error:@"Snippets changed. Cancel this edit and try again." row:row typed:typed];
        return;
    }
    busy = YES;
    StringBuilder error;
    const StringView input = utf8(value);
    const auto result = saveSetting(*composer, row->info, value ? &input : nullptr, StringView(expectedFile), existed, error);
    busy = NO;
    if (result == SettingsStatus::Saved || result == SettingsStatus::Unchanged) {
        row->dirty = row->invalid = NO;
        if (result == SettingsStatus::Saved) {
            [self synchronize:Update::Saved];
            if (!locked) {
                [self message:[row->timing.stringValue isEqualToString:@"Restart"] ? @"Saved. Restart required" :
                             row->info.key == u8"dump" ? @"Saved. Applies to new sessions" : @"Saved" error:NO];
            }
        } else {
            [self refreshRow:row];
        }
        return;
    }
    locked = result == SettingsStatus::Conflict || result == SettingsStatus::ReloadFailed;
    [self error:text(error) row:row typed:typed];
    if (locked) {
        busy = YES;
        for (TerminalSettingsRow* other in rows) {
            if (other != row) {
                [self update:other buffer:error];
            }
        }
        [self arrange];
        busy = NO;
    }
}

- (void)submit:(TerminalSettingsRow*)row value:(NSString*)value typed:(BOOL)typed {
    if (busy || !shown || window.attachedSheet || locked) {
        if (typed) {
            row->dirty = YES;
        }
        return;
    }
    if (value && !value.UTF8String) {
        [self error:[row->title.stringValue stringByAppendingString:@": Invalid UTF-8 text"] row:row typed:typed];
        return;
    }
    if (typed && row->kind == SettingKind::Color) {
        NSString* trimmed = [value stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        const bool optional = row->info.key == u8"sidebarColor" || row->info.key == u8"sidebarTabColor";
        if (optional && !trimmed.length) {
            value = nil; // nil removes the override -> Automatic (same path as the Reset button)
        } else {
            value = normalizeColor(value);
            if (!value) {
                [self error:[row->title.stringValue stringByAppendingString:@": Enter three or six hex digits, for example #112233"] row:row typed:typed];
                return;
            }
        }
    } else if (value && row->info.key == u8"colorScheme") {
        const TerminalColorScheme* scheme = TerminalColorScheme::find(utf8(value));
        if (!scheme) {
            [self error:@"Color scheme: Unknown color scheme" row:row typed:typed];
            return;
        }
        value = text(scheme->name);
    }
    TomlAssignment assignment{.key = row->info.key};
    const StringView file(expectedFile);
    if (locateSetting(*ObjPool::fromMemory(), file, assignment) && assignment.found && !assignment.conflict) {
        const StringView old(file.data() + assignment.valueBegin, file.data() + assignment.valueEnd);
        const BOOL environment = old.search(u8"${") != nullptr;
        if (assignment.commented || environment) {
            NSAlert* alert = [[[NSAlert alloc] init] autorelease];
            alert.messageText = assignment.commented ? @"Replace comments inside this list?" : @"Replace the environment template?";
            alert.informativeText = assignment.commented && environment ? @"Replace the environment template?" : row->title.stringValue;
            [alert addButtonWithTitle:@"Cancel"];
            NSButton* replace = [alert addButtonWithTitle:@"Replace"];
            if (@available(macOS 11.0, *)) {
                replace.hasDestructiveAction = YES;
            }
            NSString* proposal = [[value copy] autorelease];
            [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse response) {
                if (!shown) {
                    return;
                }
                const BOOL close = closeAfterSheet;
                closeAfterSheet = NO;
                if (response == NSAlertSecondButtonReturn) {
                    [self save:row value:proposal typed:typed];
                    [self published];
                    if (close) {
                        [window performClose:self];
                    }
                } else {
                    if (![row isKindOfClass:TerminalSettingsSnippetsRow.class]) {
                        [row restore];
                    }
                    [self synchronize:Update::Published];
                }
            }];
            return;
        }
    }
    [self save:row value:value typed:typed];
}

- (BOOL)windowShouldClose:(NSWindow*)sender {
    [window makeFirstResponder:nil];
    if (window.attachedSheet) {
        closeAfterSheet = YES;
        return NO;
    }
    TerminalSettingsRow* draft = [self draft];
    if (!saveFailed && !draft) {
        return YES;
    }
    NSAlert* alert = [[[NSAlert alloc] init] autorelease];
    alert.messageText = @"Discard unsaved changes?";
    alert.informativeText = draft && draft->note.stringValue.length ? draft->note.stringValue : status.stringValue;
    [alert addButtonWithTitle:@"Keep Editing"];
    NSButton* discard = [alert addButtonWithTitle:@"Discard"];
    if (@available(macOS 11.0, *)) {
        discard.hasDestructiveAction = YES;
    }
    discard.keyEquivalent = @"d";
    discard.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse response) {
        if (!shown) {
            return;
        }
        if (response == NSAlertSecondButtonReturn) {
            [window close];
            return;
        }
        [self published];
        if (draft) {
            if (draft.hidden) {
                [sidebar selectRowIndexes:[NSIndexSet indexSetWithIndex:draft->section] byExtendingSelection:NO];
                [self selectCategory:sidebar];
            }
            [draft scrollRectToVisible:draft.bounds];
            [window makeFirstResponder:draft->field ?: (NSView*)draft->list];
        }
    }];
    return NO;
}

- (void)windowWillClose:(NSNotification*)notification {
    queued = shown = NO;
    for (TerminalSettingsRow* row in rows) {
        row->dirty = row->invalid = NO;
        [row deactivateColor];
        [row closeFontPopover];
    }
}

@end

#endif
