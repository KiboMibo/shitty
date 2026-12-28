/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#include "ui_quick_access.h"

#include "composer.h"
#include "options.h"
#include "session.h"
#include "tint_coat.h"

#include <lib/vterm/listener.h>
#include <lib/vterm/vterm.h>
#include <plt/window.h>
#include <std/mem/obj_pool.h>
#include <std/str/view.h>

#define Point MacLegacyPoint
#define Rect MacLegacyRect
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#undef Rect
#undef Point

using namespace stl;

namespace {
    struct QuickAccessUi;

    NSString* quickAccessText(StringView text) {
        NSString* result = [[NSString alloc] initWithBytes:text.data() length:text.length() encoding:NSUTF8StringEncoding];
        // CLI arguments need not be UTF-8. This affects display only; NSData
        // below always owns the exact bytes handed to the paste transport.
        if (result == nil) {
            result = [[NSString alloc] initWithBytes:text.data() length:text.length() encoding:NSISOLatin1StringEncoding];
        }
        return [result autorelease];
    }

    NSColor* quickAccessColor(Color color, CGFloat alpha = 1.0) {
        return [NSColor colorWithSRGBRed:color.red / 255.0 green:color.green / 255.0 blue:color.blue / 255.0 alpha:alpha];
    }
}

@interface TerminalQuickAccessItem: NSObject {
    @public
    NSString* name;
    NSString* command;
    NSData* bytes;
}
@end

@interface TerminalQuickAccessController: NSObject <NSWindowDelegate, NSSearchFieldDelegate, NSTableViewDataSource, NSTableViewDelegate> {
    @public
    QuickAccessUi* owner;
    NSSearchField* search;
    @private
    NSPanel* panel;
    NSTableView* table;
    NSTextField* emptyState;
    NSArray<TerminalQuickAccessItem*>* items;
    NSArray<TerminalQuickAccessItem*>* matches;
    BOOL dismissing;
}
- (void)snapshot;
- (void)toggle;
- (void)refresh;
- (void)filter;
- (void)activate:(BOOL)submit;
- (void)dismiss:(BOOL)restoreFocus;
- (void)invalidate;
@end

// When a click or accessibility action puts focus in the table, ordinary
// typing still edits the search, while native table navigation stays native.
@interface TerminalQuickAccessTable: NSTableView
@end

namespace {
    struct CallQuickAccess final: Listener {
        explicit CallQuickAccess(QuickAccessUi& parent_)
            : parent(parent_)
        {
        }
        void onListen(void*) override;
        QuickAccessUi& parent;
    };

    struct CallQuickAccessConfig final: Listener {
        explicit CallQuickAccessConfig(QuickAccessUi& parent_)
            : parent(parent_)
        {
        }
        void onListen(void*) override;
        QuickAccessUi& parent;
    };

    struct QuickAccessUi {
        explicit QuickAccessUi(Composer& composer_)
            : composer(composer_)
        {
            controller = [[TerminalQuickAccessController alloc] init];
            controller->owner = this;
            composer.quickAccessListeners.pushBack(&open);
            composer.configChangedListeners.pushBack(&configChanged);
        }

        ~QuickAccessUi() {
            open.unlink();
            configChanged.unlink();
            [controller invalidate];
            [controller release];
        }

        Composer& composer;
        CallQuickAccess open{*this};
        CallQuickAccessConfig configChanged{*this};
        TerminalQuickAccessController* controller;
    };
}

void CallQuickAccess::onListen(void*) {
    TerminalQuickAccessController* const target = parent.controller;
    [target snapshot];
    // Input/config listeners can run on client fibers. Only Foundation
    // snapshots run there; AppKit work belongs on the native main stack.
    dispatch_async(dispatch_get_main_queue(), ^{
        if (target->owner != nullptr) {
            [target toggle];
        }
    });
}

void CallQuickAccessConfig::onListen(void*) {
    TerminalQuickAccessController* const target = parent.controller;
    // Config::publish destroys the previous options pool after listeners
    // return, so no options-backed views may escape this synchronous copy.
    [target snapshot];
    dispatch_async(dispatch_get_main_queue(), ^{
        if (target->owner != nullptr) {
            [target refresh];
        }
    });
}

@implementation TerminalQuickAccessItem
- (void)dealloc {
    [name release];
    [command release];
    [bytes release];
    [super dealloc];
}
@end

@implementation TerminalQuickAccessTable
- (void)keyDown:(NSEvent*)event {
    TerminalQuickAccessController* const controller = (TerminalQuickAccessController*)(self.delegate);
    if (event.keyCode == 36 || event.keyCode == 76) {
        [controller activate:(event.modifierFlags & NSEventModifierFlagShift) == 0];
    } else if (event.keyCode == 53) {
        [controller dismiss:YES];
    } else if (event.keyCode == 125 || event.keyCode == 126 || event.keyCode == 48) {
        [super keyDown:event];
    } else {
        [self.window makeFirstResponder:controller->search];
        [self.window sendEvent:event];
    }
}
@end

@implementation TerminalQuickAccessController

- (void)snapshot {
    NSMutableArray<TerminalQuickAccessItem*>* const next = [[NSMutableArray alloc] init];
    for (const CommandSnippet& snippet : owner->composer.opts->snippets) {
        TerminalQuickAccessItem* const item = [[TerminalQuickAccessItem alloc] init];
        item->name = [quickAccessText(snippet.name) retain];
        item->command = [quickAccessText(snippet.command) retain];
        item->bytes = [[NSData alloc] initWithBytes:snippet.command.data() length:snippet.command.length()];
        [next addObject:item];
        [item release];
    }
    // Copies are made synchronously (Config::publish frees the old options
    // pool after listeners return); the swap + reload run in one main-queue
    // turn so a visible table never flickers to zero rows. filter rebuilds
    // matches, reloads the table and restores selection in that same turn,
    // which is the stale-selection safety the old matches = nil gave.
    dispatch_async(dispatch_get_main_queue(), ^{
        if (owner == nullptr) {
            [next release];
            return;
        }
        [items release];
        items = next;
        [self filter];
    });
}

- (void)buildPanel {
    panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0, 0, 560, 360)
                                      styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskNonactivatingPanel
                                        backing:NSBackingStoreBuffered defer:NO];
    panel.title = @"Command snippets";
    panel.releasedWhenClosed = NO;
    panel.floatingPanel = YES;
    panel.becomesKeyOnlyIfNeeded = NO;
    panel.hidesOnDeactivate = NO;
    panel.collectionBehavior = NSWindowCollectionBehaviorTransient | NSWindowCollectionBehaviorFullScreenAuxiliary;
    panel.delegate = self;
    panel.contentView.wantsLayer = YES;

    search = [[[NSSearchField alloc] initWithFrame:NSMakeRect(16, 310, 528, 28)] autorelease];
    search.placeholderString = @"Search snippets";
    search.accessibilityLabel = @"Search command snippets";
    search.delegate = self;
    search.sendsSearchStringImmediately = YES;
    search.autoresizingMask = NSViewWidthSizable | NSViewMinYMargin;
    [panel.contentView addSubview:search];

    NSScrollView* const scroll = [[[NSScrollView alloc] initWithFrame:NSMakeRect(16, 48, 528, 248)] autorelease];
    scroll.hasVerticalScroller = YES;
    scroll.drawsBackground = NO;
    scroll.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    table = [[[TerminalQuickAccessTable alloc] initWithFrame:scroll.bounds] autorelease];
    NSTableColumn* const column = [[[NSTableColumn alloc] initWithIdentifier:@"snippet"] autorelease];
    column.width = scroll.bounds.size.width;
    [table addTableColumn:column];
    table.headerView = nil;
    table.rowHeight = 48;
    table.intercellSpacing = NSMakeSize(0, 0);
    table.backgroundColor = NSColor.clearColor;
    table.columnAutoresizingStyle = NSTableViewLastColumnOnlyAutoresizingStyle;
    table.allowsEmptySelection = YES;
    table.allowsMultipleSelection = NO;
    table.accessibilityLabel = @"Command snippets";
    table.delegate = self;
    table.dataSource = self;
    table.target = self;
    table.doubleAction = @selector(activateSelection:);
    scroll.documentView = table;
    [panel.contentView addSubview:scroll];

    emptyState = [NSTextField wrappingLabelWithString:@""];
    emptyState.frame = NSMakeRect(24, 150, 512, 48);
    emptyState.alignment = NSTextAlignmentCenter;
    emptyState.textColor = NSColor.secondaryLabelColor;
    emptyState.autoresizingMask = NSViewWidthSizable | NSViewMinYMargin | NSViewMaxYMargin;
    [panel.contentView addSubview:emptyState];

    NSTextField* const hint = [NSTextField labelWithString:@"Enter runs · Shift+Enter pastes · Esc closes"];
    hint.frame = NSMakeRect(16, 16, 528, 18);
    hint.font = [NSFont systemFontOfSize:NSFont.smallSystemFontSize];
    hint.textColor = NSColor.secondaryLabelColor;
    hint.autoresizingMask = NSViewWidthSizable;
    [panel.contentView addSubview:hint];
    [[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(appDeactivated:) name:NSApplicationDidResignActiveNotification object:NSApp];
}

- (void)applyTheme {
    const Composer& composer = owner->composer;
    const Color background = composer.vtConfig.config->bg;
    const Color foreground = composer.vtConfig.config->fg;
    const Color target = composer.opts->sidebarColorSet ? composer.opts->sidebarColor : Color{
        (u8)((background.red * 94u + foreground.red * 6u) / 100u),
        (u8)((background.green * 94u + foreground.green * 6u) / 100u),
        (u8)((background.blue * 94u + foreground.blue * 6u) / 100u),
    };
    const TintCoat coat = thinnestCoat(target, background);
    panel.backgroundColor = quickAccessColor(background);
    panel.contentView.layer.backgroundColor = quickAccessColor(coat.color, coat.alpha / 255.0).CGColor;
    // Native label/selection colors must match the terminal's lightness,
    // not the system appearance (a dark terminal may run in light mode).
    const bool dark = target.red * 299u + target.green * 587u + target.blue * 114u < 128000u;
    panel.appearance = [NSAppearance appearanceNamed:dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
}

- (void)toggle {
    if (panel.visible) {
        [self dismiss:YES];
        return;
    }
    Composer& composer = owner->composer;
    if (composer.window == nullptr) {
        return;
    }
    const plt::RenderContext context = composer.window->renderContext();
    if (context.backend != plt::RenderBackend::Cocoa) {
        return;
    }
    NSWindow* const parent = (__bridge NSWindow*)(context.window);
    if (parent == nil || !parent.visible) {
        return;
    }
    if (panel == nil) {
        [self buildPanel];
    }
    search.stringValue = @"";
    [self applyTheme];
    [self filter];
    NSRect frame = panel.frame;
    frame.origin = NSMakePoint(NSMidX(parent.frame) - frame.size.width / 2, NSMidY(parent.frame) - frame.size.height / 2);
    [panel setFrame:[panel constrainFrameRect:frame toScreen:parent.screen] display:NO];
    panel.level = parent.level > NSFloatingWindowLevel ? parent.level : NSFloatingWindowLevel;
    // The quick-window blur guard recognizes a visible nonactivating child.
    // Establish both facts before asking AppKit to transfer key status.
    [parent addChildWindow:panel ordered:NSWindowAbove];
    [panel orderFront:nil];
    [panel makeKeyWindow];
    [panel makeFirstResponder:search];
}

- (void)refresh {
    if (panel.visible) {
        [self applyTheme];
        [self filter];
    }
}

- (void)filter {
    NSString* const query = search.stringValue;
    NSMutableArray<TerminalQuickAccessItem*>* const next = [[NSMutableArray alloc] init];
    for (TerminalQuickAccessItem* item in items) {
        if (query.length == 0 || [item->name rangeOfString:query options:NSCaseInsensitiveSearch].location != NSNotFound
            || [item->command rangeOfString:query options:NSCaseInsensitiveSearch].location != NSNotFound) {
            [next addObject:item];
        }
    }
    [matches release];
    matches = next;
    [table reloadData];
    if (matches.count != 0) {
        [table selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
        [table scrollRowToVisible:0];
    } else {
        [table deselectAll:nil];
    }
    emptyState.stringValue = items.count == 0 ? @"Add snippet = [\"name=command\"] to the config" : @"No matching snippets";
    emptyState.hidden = matches.count != 0;
}

- (NSInteger)numberOfRowsInTableView:(NSTableView*)sender {
    (void)sender;
    return (NSInteger)(matches.count);
}

- (NSView*)tableView:(NSTableView*)sender viewForTableColumn:(NSTableColumn*)column row:(NSInteger)row {
    (void)column;
    if (row < 0 || (NSUInteger)(row) >= matches.count) {
        return nil;
    }
    NSTableCellView* cell = [sender makeViewWithIdentifier:@"snippet" owner:self];
    if (cell == nil) {
        cell = [[[NSTableCellView alloc] initWithFrame:NSMakeRect(0, 0, sender.bounds.size.width, 48)] autorelease];
        cell.identifier = @"snippet";
        NSTextField* const title = [NSTextField labelWithString:@""];
        title.frame = NSMakeRect(8, 25, cell.bounds.size.width - 16, 18);
        title.font = [NSFont systemFontOfSize:13 weight:NSFontWeightMedium];
        title.lineBreakMode = NSLineBreakByTruncatingTail;
        title.autoresizingMask = NSViewWidthSizable;
        cell.textField = title;
        [cell addSubview:title];
        NSTextField* const subtitle = [NSTextField labelWithString:@""];
        subtitle.tag = 1;
        subtitle.frame = NSMakeRect(8, 5, cell.bounds.size.width - 16, 16);
        subtitle.font = [NSFont monospacedSystemFontOfSize:11 weight:NSFontWeightRegular];
        subtitle.textColor = NSColor.secondaryLabelColor;
        subtitle.lineBreakMode = NSLineBreakByTruncatingTail;
        subtitle.autoresizingMask = NSViewWidthSizable;
        [cell addSubview:subtitle];
    }
    TerminalQuickAccessItem* const item = matches[(NSUInteger)(row)];
    cell.textField.stringValue = item->name;
    ((NSTextField*)[cell viewWithTag:1]).stringValue = item->command;
    cell.accessibilityLabel = [NSString stringWithFormat:@"%@ — %@", item->name, item->command];
    return cell;
}

- (void)controlTextDidChange:(NSNotification*)notification {
    (void)notification;
    [self filter];
}

- (BOOL)control:(NSControl*)control textView:(NSTextView*)textView doCommandBySelector:(SEL)selector {
    (void)control;
    (void)textView;
    if (selector == @selector(cancelOperation:)) {
        [self dismiss:YES];
    } else if (selector == @selector(insertNewline:) || selector == @selector(insertLineBreak:)) {
        [self activate:(NSApp.currentEvent.modifierFlags & NSEventModifierFlagShift) == 0];
    } else if (selector == @selector(moveUp:) || selector == @selector(moveDown:)) {
        if (matches.count != 0) {
            NSInteger row = table.selectedRow;
            row = row < 0 ? 0 : row + (selector == @selector(moveDown:) ? 1 : -1);
            row = MAX(0, MIN(row, (NSInteger)(matches.count) - 1));
            [table selectRowIndexes:[NSIndexSet indexSetWithIndex:(NSUInteger)(row)] byExtendingSelection:NO];
            [table scrollRowToVisible:row];
        }
    } else {
        return NO;
    }
    return YES;
}

- (void)activateSelection:(id)sender {
    (void)sender;
    [self activate:(NSApp.currentEvent.modifierFlags & NSEventModifierFlagShift) == 0];
}

- (void)activate:(BOOL)submit {
    const NSInteger row = table.selectedRow;
    if (owner == nullptr || row < 0 || (NSUInteger)(row) >= matches.count) {
        return;
    }
    SessionSet* const sessions = owner->composer.sessions;
    if (sessions == nullptr || sessions->count() == 0) {
        return;
    }
    if (sessions->paneExited(sessions->focusedPane(sessions->activeIndex()))) {
        return;
    }
    Vterm* const terminal = sessions->activeTerminal();
    if (terminal == nullptr) {
        return;
    }
    NSData* const bytes = matches[(NSUInteger)(row)]->bytes;
    terminal->paste(StringView((const u8*)(bytes.bytes), bytes.length), submit);
    [self dismiss:YES];
}

- (void)dismiss:(BOOL)restoreFocus {
    if (dismissing || panel == nil) {
        return;
    }
    dismissing = YES;
    NSWindow* const parent = panel.parentWindow;
    [parent removeChildWindow:panel];
    [panel orderOut:nil];
    if (restoreFocus && NSApp.active && parent.visible) {
        [parent makeFirstResponder:parent.contentView];
        [parent makeKeyWindow];
    }
    dismissing = NO;
}

- (BOOL)windowShouldClose:(NSWindow*)sender {
    (void)sender;
    [self dismiss:YES];
    return NO;
}

- (void)windowDidResignKey:(NSNotification*)notification {
    (void)notification;
    // A resign notification can precede the next window becoming key.
    // Check after that transition, without retaining a terminal pointer.
    dispatch_async(dispatch_get_main_queue(), ^{
        if (owner == nullptr || panel.keyWindow || panel.parentWindow == nil) {
            return;
        }
        NSWindow* const parent = panel.parentWindow;
        [self dismiss:NO];
        if (owner->composer.opts->quick && !parent.keyWindow) {
            owner->composer.window->requestHide();
        }
    });
}

- (void)appDeactivated:(NSNotification*)notification {
    (void)notification;
    if (owner == nullptr || panel.parentWindow == nil) {
        return;
    }
    [self dismiss:NO];
    // The terminal already resigned key to the panel, so it will not get
    // another blur when the application deactivates.
    if (owner->composer.opts->quick) {
        owner->composer.window->requestHide();
    }
}

- (void)invalidate {
    owner = nullptr;
    [[NSNotificationCenter defaultCenter] removeObserver:self];
    panel.delegate = nil;
    search.delegate = nil;
    table.delegate = nil;
    table.dataSource = nil;
    table.target = nil;
    [self dismiss:NO];
}

- (void)dealloc {
    [panel release];
    [items release];
    [matches release];
    [super dealloc];
}
@end

void createQuickAccessUi(ObjPool& owner, Composer& composer) {
    owner.make<QuickAccessUi>(composer);
}
