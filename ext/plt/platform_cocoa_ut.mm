#include "platform_cocoa.h"

#include <std/tst/ut.h>
#include <std/mem/obj_pool.h>
#include <plt/platform.h>
#include <plt/window.h>

#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <objc/runtime.h>
#import <pthread.h>

using namespace plt;
using namespace stl;

// The SDK gates platform_cocoa.mm defines locally, not in a header. The test
// mirrors them so the glass branch compiles under the same SDK condition the
// product uses. Without this the test's `#if PLT_SDK_MACOS_26` would be 0 (the
// macro is invisible here), the glass assertions would be preprocessed away,
// and the test would always assert the frosted fallback even where the product
// builds glass - a green that proves nothing on the glass path.
#if defined(MAC_OS_VERSION_26_0) && MAC_OS_X_VERSION_MAX_ALLOWED >= MAC_OS_VERSION_26_0
#define PLT_TEST_SDK_MACOS_26 1
#else
#define PLT_TEST_SDK_MACOS_26 0
#endif
#if defined(MAC_OS_VERSION_27_0) && MAC_OS_X_VERSION_MAX_ALLOWED >= MAC_OS_VERSION_27_0
#define PLT_TEST_SDK_MACOS_27 1
#else
#define PLT_TEST_SDK_MACOS_27 0
#endif

namespace {
    NSEvent* keyEvent(NSString* characters, NSString* base, NSEventModifierFlags flags, unsigned short keyCode) {
        return [NSEvent keyEventWithType:NSEventTypeKeyDown
                                location:NSMakePoint(0, 0)
                           modifierFlags:flags
                               timestamp:0
                            windowNumber:0
                                 context:nil
                              characters:characters
             charactersIgnoringModifiers:base
                               isARepeat:NO
                                 keyCode:keyCode];
    }

    // What the *currently selected* keyboard layout answers for a
    // physical key, asked of Carbon directly rather than of the AppKit
    // call under test - an independent second opinion, not a restatement
    // of the implementation.
    u32 activeLayoutLevel(unsigned short keyCode, UInt32 carbonModifiers) {
        TISInputSourceRef source = TISCopyCurrentKeyboardLayoutInputSource();
        if (source == nullptr) {
            return 0;
        }
        u32 result = 0;
        auto layoutData = (CFDataRef)(TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData));
        if (layoutData != nullptr) {
            const auto* layout = (const UCKeyboardLayout*)(CFDataGetBytePtr(layoutData));
            UInt32 deadKeys = 0;
            UniChar characters[4];
            UniCharCount length = 0;
            if (UCKeyTranslate(layout, keyCode, kUCKeyActionDisplay, carbonModifiers, LMGetKbdType(), kUCKeyTranslateNoDeadKeysBit, &deadKeys, 4, &length, characters) == noErr && length != 0) {
                result = characters[0];
            }
        }
        CFRelease(source);
        return result;
    }
}

// Window/backdrop construction helpers, shared by the Window and Backdrop
// suites (both create real windows through createCocoaPlatform).
namespace {
    plt::WindowOptions backdropOptions(plt::Backdrop backdrop, u16 opacity, u16 quickCornerRadius = 0) {
        plt::WindowOptions options;
        options.width = 200;
        options.height = 120;
        options.decorations = true;
        options.quick = true;
        options.backgroundOpacity = opacity;
        options.backdrop = backdrop;
        options.quickCornerRadius = quickCornerRadius;
        return options;
    }

    NSWindow* nativeCocoaWindow(plt::Window& window) {
        const plt::RenderContext context = window.renderContext();
        // Check the backend tag before the bridge cast: every backend hands
        // back a non-null .window, and the headless one points it at a render
        // target that bridges fine and dies on the first message (window.h).
        STD_INSIST(context.backend == plt::RenderBackend::Cocoa);
        STD_INSIST(context.window != nullptr);
        return (__bridge NSWindow*)(context.window);
    }

    // The backdrop is the frame-view sibling the constructor places below the
    // content view. Identified by class, not by position, so a backdrop that
    // landed in the wrong place is still found and the ordering assertion
    // below is what catches the misplacement.
    NSView* frameBackdrop(NSWindow* window) {
        NSView* const content = window.contentView;
        NSView* const frame = content.superview;
        if (frame == nil) {
            return nil;
        }
        const Class frosted = NSClassFromString(@"PltBackdropView");
        const Class glass = NSClassFromString(@"PltGlassView");
        for (NSView* const sibling in frame.subviews) {
            if (sibling == content) {
                continue;
            }
            if ((frosted != Nil && [sibling isKindOfClass:frosted]) ||
                (glass != Nil && [sibling isKindOfClass:glass])) {
                return sibling;
            }
        }
        return nil;
    }

    bool contentIsPltView(NSWindow* window) {
        const Class pltView = NSClassFromString(@"PltView");
        return pltView != Nil && [window.contentView isKindOfClass:pltView];
    }

    // PltGlassView's concentricFloor is a @public ivar, not a property, and
    // the class is declared in the .mm rather than a header. Read it through
    // the runtime instead of redeclaring the class (a second @interface of
    // the same name would collide at load).
    CGFloat glassConcentricFloor(NSView* glass) {
        const Class cls = NSClassFromString(@"PltGlassView");
        if (cls == Nil) {
            return -1.0;
        }
        Ivar const ivar = class_getInstanceVariable(cls, "concentricFloor");
        if (ivar == nullptr) {
            return -1.0;
        }
        return *(CGFloat*)((char*)(__bridge void*)glass + ivar_getOffset(ivar));
    }
}

STD_TEST_SUITE(PlatformCocoaWindow) {
    STD_TEST(DecorationOptionSelectsTheWindowStyle) {
        const NSWindowStyleMask decorated = (NSWindowStyleMask)cocoaWindowStyleMask(true);
        STD_INSIST((decorated & NSWindowStyleMaskTitled) != 0);
        STD_INSIST((decorated & NSWindowStyleMaskClosable) != 0);
        STD_INSIST((decorated & NSWindowStyleMaskMiniaturizable) != 0);
        STD_INSIST((decorated & NSWindowStyleMaskResizable) != 0);

        const NSWindowStyleMask borderless = (NSWindowStyleMask)cocoaWindowStyleMask(false);
        STD_INSIST((borderless & NSWindowStyleMaskTitled) == 0);
        STD_INSIST((borderless & NSWindowStyleMaskClosable) == 0);
        STD_INSIST((borderless & NSWindowStyleMaskMiniaturizable) == 0);
        STD_INSIST((borderless & NSWindowStyleMaskResizable) != 0);
    }

    // A Regular-policy application gets a menu bar whether or not it
    // supplies one, so an app with no NSMenu shows an empty "Example" menu
    // when the pointer reaches the top of a fullscreen window. The same
    // gap loses Cmd+Q, which is a menu key equivalent rather than a key
    // event: with no item carrying it, nothing quits.
    STD_TEST(MainMenuCarriesTheApplicationItems) {
        @autoreleasepool {
            NSMenu* const menu = cocoaBuildMainMenu(@"Example");
            STD_INSIST(menu != nil);
            STD_INSIST(menu.numberOfItems >= 1);

            NSMenu* const application = [menu itemAtIndex:0].submenu;
            STD_INSIST(application != nil);
            STD_INSIST(application.numberOfItems > 0);

            NSMenuItem* quit = nil;
            for (NSMenuItem* item in application.itemArray) {
                if ([item.keyEquivalent isEqualToString:@"q"]) {
                    quit = item;
                }
            }
            STD_INSIST(quit != nil);
            STD_INSIST(quit.action == @selector(terminate:));
            STD_INSIST((quit.keyEquivalentModifierMask & NSEventModifierFlagCommand) != 0);
        }
    }

    STD_TEST(WindowSubclassOverridesKeyEligibility) {
        const Class windowClass = NSClassFromString(@"PltWindow");
        STD_INSIST(windowClass != Nil);
        const Method implementation = class_getInstanceMethod(windowClass, @selector(canBecomeKeyWindow));
        const Method inherited = class_getInstanceMethod([NSWindow class], @selector(canBecomeKeyWindow));
        STD_INSIST(implementation != nullptr);
        STD_INSIST(inherited != nullptr);
        STD_INSIST(method_getImplementation(implementation) != method_getImplementation(inherited));
    }

    STD_TEST(ResizePolicyDistinguishesLiveAndManagedProposals) {
        STD_INSIST(cocoaResizeUsesExactProposal(true, true, true));
        STD_INSIST(cocoaResizeUsesExactProposal(true, true, false));
        STD_INSIST(cocoaResizeUsesExactProposal(false, true, false));
        STD_INSIST(!cocoaResizeUsesExactProposal(false, true, true));
        // Preserve the bootstrap fallback before the content view exists.
        STD_INSIST(!cocoaResizeUsesExactProposal(false, false, false));
    }

    // The full HIG bar: the Application menu is preserved exactly (the
    // Settings… insertion in ui_settings.mm locates hide: in the first
    // submenu), and Edit/Window/Help join it. Every Edit item carries a
    // nil target so the responder chain decides: disabled over the
    // terminal (the key falls through to InputBindings), live over a
    // field editor.
    STD_TEST(MainMenuCarriesTheStandardEditWindowAndHelpMenus) {
        @autoreleasepool {
            NSMenu* const menu = cocoaBuildMainMenu(@"Example");
            STD_INSIST(menu.numberOfItems == 4);

            NSMenuItem* (^byAction)(NSMenu*, SEL) = ^NSMenuItem*(NSMenu* m, SEL action) {
                for (NSMenuItem* item in m.itemArray) {
                    if (item.action == action) {
                        return item;
                    }
                }
                return nil;
            };

            NSMenu* const application = [menu itemAtIndex:0].submenu;
            STD_INSIST(byAction(application, @selector(orderFrontStandardAboutPanel:)) != nil);
            NSMenuItem* const hide = byAction(application, @selector(hide:));
            STD_INSIST(hide != nil);
            STD_INSIST([hide.keyEquivalent isEqualToString:@"h"]);
            NSMenuItem* const quit = byAction(application, @selector(terminate:));
            STD_INSIST(quit != nil);
            STD_INSIST([quit.keyEquivalent isEqualToString:@"q"]);
            STD_INSIST(quit.keyEquivalentModifierMask == NSEventModifierFlagCommand);

            NSMenu* const edit = [menu itemAtIndex:1].submenu;
            STD_INSIST([edit.title isEqualToString:@"Edit"]);
            NSMenuItem* const undo = byAction(edit, @selector(undo:));
            STD_INSIST(undo != nil);
            STD_INSIST([undo.keyEquivalent isEqualToString:@"z"]);
            STD_INSIST(undo.keyEquivalentModifierMask == NSEventModifierFlagCommand);
            NSMenuItem* const redo = byAction(edit, @selector(redo:));
            STD_INSIST(redo != nil);
            STD_INSIST([redo.keyEquivalent isEqualToString:@"z"]);
            STD_INSIST(redo.keyEquivalentModifierMask == (NSEventModifierFlagCommand | NSEventModifierFlagShift));
            NSMenuItem* const cut = byAction(edit, @selector(cut:));
            STD_INSIST(cut != nil);
            STD_INSIST([cut.keyEquivalent isEqualToString:@"x"]);
            STD_INSIST(cut.keyEquivalentModifierMask == NSEventModifierFlagCommand);
            NSMenuItem* const copy = byAction(edit, @selector(copy:));
            STD_INSIST(copy != nil);
            STD_INSIST([copy.keyEquivalent isEqualToString:@"c"]);
            STD_INSIST(copy.keyEquivalentModifierMask == NSEventModifierFlagCommand);
            NSMenuItem* const paste = byAction(edit, @selector(paste:));
            STD_INSIST(paste != nil);
            STD_INSIST([paste.keyEquivalent isEqualToString:@"v"]);
            STD_INSIST(paste.keyEquivalentModifierMask == NSEventModifierFlagCommand);
            NSMenuItem* const selectAll = byAction(edit, @selector(selectAll:));
            STD_INSIST(selectAll != nil);
            STD_INSIST([selectAll.keyEquivalent isEqualToString:@"a"]);
            STD_INSIST(selectAll.keyEquivalentModifierMask == NSEventModifierFlagCommand);
            NSMenuItem* const editItems[] = {undo, redo, cut, copy, paste, selectAll};
            for (NSMenuItem* const item : editItems) {
                STD_INSIST(item.target == nil);
            }
            // A separator sits between Redo and Cut.
            const NSUInteger redoIndex = [edit indexOfItem:redo];
            STD_INSIST((NSInteger)(redoIndex + 2) < edit.numberOfItems);
            STD_INSIST([edit itemAtIndex:redoIndex + 1].separatorItem);
            STD_INSIST([edit itemAtIndex:redoIndex + 2].action == @selector(cut:));

            NSMenu* const window = [menu itemAtIndex:2].submenu;
            STD_INSIST([window.title isEqualToString:@"Window"]);
            NSMenuItem* const minimize = byAction(window, @selector(performMiniaturize:));
            STD_INSIST(minimize != nil);
            STD_INSIST([minimize.keyEquivalent isEqualToString:@"m"]);
            STD_INSIST(minimize.keyEquivalentModifierMask == NSEventModifierFlagCommand);
            STD_INSIST(byAction(window, @selector(performZoom:)) != nil);
            NSMenuItem* const fullScreen = byAction(window, @selector(toggleFullScreen:));
            STD_INSIST(fullScreen != nil);
            STD_INSIST([fullScreen.keyEquivalent isEqualToString:@"f"]);
            STD_INSIST(fullScreen.keyEquivalentModifierMask == (NSEventModifierFlagCommand | NSEventModifierFlagControl));
            STD_INSIST(byAction(window, @selector(arrangeInFront:)) != nil);

            // Empty is fine: AppKit injects the native search item.
            STD_INSIST([[menu itemAtIndex:3].submenu.title isEqualToString:@"Help"]);
        }
    }

    // The fall-through precondition: PltView implements none of the Edit
    // selectors, so with the terminal first responder the items
    // auto-disable and ⌘C/⌘V/⌘X/⌘A/⌘Z reach keyDown:/InputBindings.
    STD_TEST(TerminalViewDoesNotImplementEditMenuActions) {
        const Class cls = NSClassFromString(@"PltView");
        STD_INSIST(cls != Nil);
        const SEL actions[] = {
            @selector(undo:), @selector(redo:), @selector(cut:),
            @selector(copy:), @selector(paste:), @selector(selectAll:),
        };
        for (const SEL action : actions) {
            STD_INSIST(![cls instancesRespondToSelector:action]);
        }
    }

    STD_TEST(WindowDisallowsNativeTabbing) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);
        Window& window = *platform->createWindow(*pool, backdropOptions(Backdrop::None, 100));
        STD_INSIST(nativeCocoaWindow(window).tabbingMode == NSWindowTabbingModeDisallowed);
    }

    STD_TEST(ApplicationDelegateAnswersTerminateAndReopen) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);
        // Creating the window runs ensureApplication, which installs the
        // delegate and registers the Window/Help menus.
        Window& window = *platform->createWindow(*pool, backdropOptions(Backdrop::None, 100));
        (void)window;

        STD_INSIST(NSApp.delegate != nil);
        STD_INSIST([NSApp.delegate isKindOfClass:NSClassFromString(@"PltApplicationDelegate")]);
        STD_INSIST([NSApp.delegate respondsToSelector:@selector(applicationShouldTerminate:)]);
        STD_INSIST([NSApp.delegate respondsToSelector:@selector(applicationShouldHandleReopen:hasVisibleWindows:)]);
        // Only terminal PltWindows exist in this process; they are skipped
        // by design, so quit proceeds.
        STD_INSIST([NSApp.delegate applicationShouldTerminate:NSApp] == NSTerminateNow);
        STD_INSIST([NSApp.delegate applicationShouldHandleReopen:NSApp hasVisibleWindows:NO] == YES);

        STD_INSIST(NSApp.windowsMenu != nil);
        STD_INSIST(NSApp.helpMenu != nil);
        NSMenu* windowSubmenu = nil;
        NSMenu* helpSubmenu = nil;
        for (NSMenuItem* item in NSApp.mainMenu.itemArray) {
            if ([item.submenu.title isEqualToString:@"Window"]) {
                windowSubmenu = item.submenu;
            }
            if ([item.submenu.title isEqualToString:@"Help"]) {
                helpSubmenu = item.submenu;
            }
        }
        STD_INSIST(NSApp.windowsMenu == windowSubmenu);
        STD_INSIST(NSApp.helpMenu == helpSubmenu);
    }
}

STD_TEST_SUITE(PlatformCocoaKey) {
    // Cocoa folds Control into characters: Ctrl+B delivers STX there, where
    // xkbcommon reports 'b'. The layout codepoint feeds the kitty-protocol
    // key field, and a C0 control is never a valid key - reporting 2 instead
    // of 98 kills every terminal-multiplexer prefix.
    STD_TEST(ControlFoldedLetterRecoversTheLayoutKey) {
        @autoreleasepool {
            const KeyInput input = keyInputFromEvent(keyEvent(@"\x02", @"b", NSEventModifierFlagControl, kVK_ANSI_B), true);
            STD_INSIST(input.key == InputKey::Printable);
            STD_INSIST((input.modifiers & InputControl) != 0);
            STD_INSIST(input.layoutCodepoint == 'b');
            STD_INSIST(input.baseCodepoint == 'b');
        }
    }

    STD_TEST(ControlFoldedPunctuationRecoversTheLayoutKey) {
        @autoreleasepool {
            // Ctrl+[ folds to ESC, the same codepoint the real Escape key
            // carries; only the Printable key may be rewritten.
            const KeyInput input = keyInputFromEvent(keyEvent(@"\x1b", @"[", NSEventModifierFlagControl, kVK_ANSI_LeftBracket), true);
            STD_INSIST(input.key == InputKey::Printable);
            STD_INSIST(input.layoutCodepoint == '[');
        }
    }

    STD_TEST(NamedKeysKeepTheirControlCodepoints) {
        @autoreleasepool {
            const KeyInput escape = keyInputFromEvent(keyEvent(@"\x1b", @"\x1b", 0, kVK_Escape), true);
            STD_INSIST(escape.key == InputKey::Escape);
            STD_INSIST(escape.layoutCodepoint == 0x1b);

            const KeyInput enter = keyInputFromEvent(keyEvent(@"\r", @"\r", 0, kVK_Return), true);
            STD_INSIST(enter.key == InputKey::Enter);
            STD_INSIST(enter.layoutCodepoint == '\r');

            const KeyInput tab = keyInputFromEvent(keyEvent(@"\t", @"\t", 0, kVK_Tab), true);
            STD_INSIST(tab.key == InputKey::Tab);
            STD_INSIST(tab.layoutCodepoint == '\t');

            const KeyInput backspace = keyInputFromEvent(keyEvent(@"\x7f", @"\x7f", 0, kVK_Delete), true);
            STD_INSIST(backspace.key == InputKey::Backspace);
            STD_INSIST(backspace.layoutCodepoint == 0x7f);
        }
    }

    STD_TEST(ControlFoldedRecoveryKeepsTheActiveLayout) {
        @autoreleasepool {
            // On a Russian layout Ctrl+B reports STX with CYRILLIC VE as
            // charactersIgnoringModifiers. The recovery restores that
            // active-layout letter - matching the Wayland level-zero
            // identity - while the base field keeps the ASCII key.
            const KeyInput input = keyInputFromEvent(keyEvent(@"\x02", @"в", NSEventModifierFlagControl, kVK_ANSI_B), true);
            STD_INSIST(input.key == InputKey::Printable);
            STD_INSIST(input.layoutCodepoint == 0x0432);
            STD_INSIST(input.baseCodepoint == 'b');
        }
    }

    // -charactersByApplyingModifiers:, which the Shift path asks for both
    // levels, re-derives them from the *currently selected* keyboard
    // layout and ignores the strings a synthetic event carries. Hard
    // coding 'a'/'A' therefore only held while the machine running the
    // test happened to sit on a Latin layout, and failed outright on a
    // Russian one, where kVK_ANSI_A answers CYRILLIC EF. The expectation
    // comes from the same live layout instead, so what is asserted is
    // the actual claim: level zero lands in layoutCodepoint and level
    // one in shiftedCodepoint, on release as well as on press.
    //
    // Both levels are read for what they are, with no precondition on
    // what they contain. Requiring them to be non-empty and to differ
    // would have traded a Latin assumption for a cased-script one:
    // Hebrew, Lao, KANA and 2-Set Hangul answer the same character at
    // both levels, and Tibetan-QWERTY and Georgian-QWERTY answer nothing
    // at level one - 28 of this machine's 251 installed layouts break one
    // of those three requirements (R2-qa round 3, I12). An empty level is
    // not a broken test either, it is the documented fallback: the Shift
    // path keeps the event's own characters when the layout has nothing
    // to offer, which is the second half of each expectation below.
    //
    // baseCodepoint stays literal on purpose - it comes from the
    // ASCII-capable layout, which is Latin by definition, and the two
    // sibling tests above pin it the same way.
    STD_TEST(ShiftedPrintableKeepsBothLayoutLevelsOnRelease) {
        @autoreleasepool {
            const u32 unshifted = activeLayoutLevel(kVK_ANSI_A, 0);
            const u32 shifted = activeLayoutLevel(kVK_ANSI_A, shiftKey >> 8);
            // 'A' on both sides is what the synthetic event below carries
            // as its own characters.
            const u32 expectedLayout = unshifted != 0 ? unshifted : (u32)('A');
            const u32 expectedShifted = shifted != 0 ? shifted : (u32)('A');

            NSEvent* const event = keyEvent(
                @"A",
                @"A",
                NSEventModifierFlagShift,
                kVK_ANSI_A
            );
            const KeyInput input = keyInputFromEvent(event, false);
            STD_INSIST(input.key == InputKey::Printable);
            STD_INSIST(input.action == InputAction::Release);
            STD_INSIST((input.modifiers & InputShift) != 0);
            STD_INSIST(input.layoutCodepoint == expectedLayout);
            STD_INSIST(input.shiftedCodepoint == expectedShifted);
            STD_INSIST(input.baseCodepoint == 'a');
        }
    }

    STD_TEST(OptionAsAltUsesTheUnmodifiedLayoutKey) {
        @autoreleasepool {
            const KeyInput input = keyInputFromEvent(
                keyEvent(@"ƒ", @"f", NSEventModifierFlagOption, kVK_ANSI_F),
                true
            );
            STD_INSIST(input.key == InputKey::Printable);
            STD_INSIST((input.modifiers & InputAlt) != 0);
            STD_INSIST(input.layoutCodepoint == 'f');
            STD_INSIST(input.baseCodepoint == 'f');
        }
    }

    STD_TEST(OptionAsAltRecoversADeadKey) {
        @autoreleasepool {
            const KeyInput input = keyInputFromEvent(
                keyEvent(@"", @"n", NSEventModifierFlagOption, kVK_ANSI_N),
                true
            );
            STD_INSIST(input.key == InputKey::Printable);
            STD_INSIST((input.modifiers & InputAlt) != 0);
            STD_INSIST(input.layoutCodepoint == 'n');
            STD_INSIST(input.baseCodepoint == 'n');
        }
    }

    STD_TEST(OptionAsAltTranslatesPunctuationWithoutOption) {
        @autoreleasepool {
            const KeyInput input = keyInputFromEvent(
                keyEvent(
                    @"…",
                    @";",
                    NSEventModifierFlagOption,
                    kVK_ANSI_Semicolon
                ),
                true
            );
            STD_INSIST(input.key == InputKey::Printable);
            STD_INSIST((input.modifiers & InputAlt) != 0);
            STD_INSIST(input.layoutCodepoint == ';');
            STD_INSIST(input.baseCodepoint == ';');
        }
    }
}

// R2-test (liquid-glass wave 2, T3). The window backdrop: which class the
// constructor puts behind the content, the gate that suppresses it, and the
// properties that keep it from taking clicks or drifting out of shape. None
// of this had an observer before - the selection lives inline in the
// WindowImpl constructor, so the only way to watch it is to build a real
// window and read its hierarchy.
//
// The windows here are never ordered front: the constructor does not show
// one, and nothing below calls requestShow(). They exist offscreen, so this
// touches no pixel of the user's desktop and takes no screenshot (CLAUDE.md,
// the five capture incidents). quick=true keeps the process an Accessory app
// (no Dock icon, no Cmd-Tab entry, no focus steal); the backdrop code is the
// same for quick and ordinary windows - it never reads options.quick.
//
// AppKit is main-thread only. The runner's default pool is synchronous
// (ThreadPool::sync runs tasks inline on the calling thread, which is main),
// and build.py invokes plt_unit_tests with no --threads. Each test asserts
// that premise rather than trusting it, so a threaded run fails loudly here
// instead of crashing inside AppKit.

STD_TEST_SUITE(PlatformCocoaBackdrop) {
    // -backgroundBlur off: no backdrop anywhere in the frame hierarchy, and
    // the content view keeps its identity (the condition three other readers
    // depend on - ui_sidebar_tabs.mm, ui_window_tint.h, render_metal.mm).
    STD_TEST(OffCreatesNoBackdropAndKeepsTheContentView) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);
        Window& window = *platform->createWindow(*pool, backdropOptions(Backdrop::None, 70));
        NSWindow* const ns = nativeCocoaWindow(window);

        STD_INSIST(frameBackdrop(ns) == nil);
        STD_INSIST(contentIsPltView(ns));
    }

    // -backgroundBlur blur: the frosted pane, below the content, with the
    // three properties T3 carried over from the old backdrop and the
    // autoresizing mask that keeps it covering the frame.
    STD_TEST(BlurCreatesTheFrostedBackdropBelowTheContent) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);
        Window& window = *platform->createWindow(*pool, backdropOptions(Backdrop::Blur, 70));
        NSWindow* const ns = nativeCocoaWindow(window);

        NSView* const backdrop = frameBackdrop(ns);
        STD_INSIST(backdrop != nil);
        STD_INSIST([backdrop isKindOfClass:NSClassFromString(@"PltBackdropView")]);

        NSVisualEffectView* const frosted = (NSVisualEffectView*)backdrop;
        STD_INSIST(frosted.material == NSVisualEffectMaterialUnderWindowBackground);
        STD_INSIST(frosted.blendingMode == NSVisualEffectBlendingModeBehindWindow);
        // Held active, not following the window's key state: the blur must
        // not disappear when the terminal loses focus.
        STD_INSIST(frosted.state == NSVisualEffectStateActive);

        STD_INSIST(backdrop.autoresizingMask == (NSViewWidthSizable | NSViewHeightSizable));
        STD_INSIST([backdrop hitTest:NSMakePoint(10, 10)] == nil);

        // Below the content view in the frame's back-to-front order.
        NSView* const frame = ns.contentView.superview;
        STD_INSIST([frame.subviews indexOfObject:backdrop] < [frame.subviews indexOfObject:ns.contentView]);
        STD_INSIST(contentIsPltView(ns));
    }

    // -backgroundBlur glass: the system's own glass on macOS 26+, the frosted
    // pane where the system has none. The branch is stated as the contract
    // rather than pinned to this machine's OS, so the same test verifies the
    // fallback on an older system. On this macOS 27 machine the glass half is
    // the one exercised; the fallback half is proven selectable by mutation
    // (forcing availability off) and handed to R2-qa for a real old-OS run.
    STD_TEST(GlassCreatesTheSystemGlassBelowTheContentWhereAvailable) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);
        Window& window = *platform->createWindow(*pool, backdropOptions(Backdrop::Glass, 70));
        NSWindow* const ns = nativeCocoaWindow(window);

        NSView* const backdrop = frameBackdrop(ns);
        STD_INSIST(backdrop != nil);
        STD_INSIST(backdrop.autoresizingMask == (NSViewWidthSizable | NSViewHeightSizable));
        STD_INSIST([backdrop hitTest:NSMakePoint(10, 10)] == nil);
        NSView* const frame = ns.contentView.superview;
        STD_INSIST([frame.subviews indexOfObject:backdrop] < [frame.subviews indexOfObject:ns.contentView]);
        STD_INSIST(contentIsPltView(ns));

#if PLT_TEST_SDK_MACOS_26
        if (@available(macOS 26.0, *)) {
            STD_INSIST([backdrop isKindOfClass:NSClassFromString(@"PltGlassView")]);
            NSGlassEffectView* const glass = (NSGlassEffectView*)backdrop;
            // Regular, not Clear: a terminal sits on top of this pane.
            STD_INSIST(glass.style == NSGlassEffectViewStyleRegular);
            // Nothing lives inside the glass - the terminal is a sibling
            // above it. The contentView placement is the one that drove the
            // window's size through Auto Layout and was rejected.
            STD_INSIST(glass.contentView == nil);
            // A glass view ships translatesAutoresizingMaskIntoConstraints NO;
            // without flipping it the autoresizing mask below is ignored and
            // the pane takes its frame from constraints nobody writes.
            STD_INSIST(glass.translatesAutoresizingMaskIntoConstraints == YES);
        } else
#endif
        {
            // The silent fallback: glass asked for, system has none.
            STD_INSIST([backdrop isKindOfClass:NSClassFromString(@"PltBackdropView")]);
            STD_INSIST(((NSVisualEffectView*)backdrop).state == NSVisualEffectStateActive);
        }
    }

    // The transparency gate is shared by both modes: at backgroundOpacity 100
    // nothing shows through, so no backdrop is created at all - not even a
    // hidden one costing the compositor a pass per frame.
    STD_TEST(OpaqueBackgroundSuppressesTheBackdropInBothModes) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);

        Window& glass = *platform->createWindow(*pool, backdropOptions(Backdrop::Glass, 100));
        STD_INSIST(frameBackdrop(nativeCocoaWindow(glass)) == nil);
        STD_INSIST(contentIsPltView(nativeCocoaWindow(glass)));

        Window& blur = *platform->createWindow(*pool, backdropOptions(Backdrop::Blur, 100));
        STD_INSIST(frameBackdrop(nativeCocoaWindow(blur)) == nil);
        STD_INSIST(contentIsPltView(nativeCocoaWindow(blur)));
    }

    // The backdrop is invisible to hit testing: its own hitTest: returns nil,
    // and a hit test on the frame never hands back the backdrop, so every
    // gesture lands where it landed before the pane existed.
    STD_TEST(BackdropIsInvisibleToHitTesting) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);

        const Backdrop modes[] = {Backdrop::Blur, Backdrop::Glass};
        for (const Backdrop mode : modes) {
            Window& window = *platform->createWindow(*pool, backdropOptions(mode, 70));
            NSWindow* const ns = nativeCocoaWindow(window);
            NSView* const backdrop = frameBackdrop(ns);
            STD_INSIST(backdrop != nil);
            STD_INSIST([backdrop hitTest:NSMakePoint(50, 50)] == nil);
            NSView* const frame = ns.contentView.superview;
            STD_INSIST([frame hitTest:NSMakePoint(50, 50)] != backdrop);
        }
    }

    // The glass's own corners follow the window radius the option asks for,
    // through the live requestCornerRadius() toggle (the fullscreen chord
    // squares and restores it). On macOS 27 the radius also becomes the floor
    // of a concentric configuration, and the configuration is what shapes the
    // glass - so both the property and the floor are asserted there.
    STD_TEST(GlassCornersFollowTheWindowRadius) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);
        Window& window = *platform->createWindow(*pool, backdropOptions(Backdrop::Glass, 70));
        NSWindow* const ns = nativeCocoaWindow(window);
        NSView* const backdrop = frameBackdrop(ns);
        STD_INSIST(backdrop != nil);

#if PLT_TEST_SDK_MACOS_26
        if (@available(macOS 26.0, *)) {
            NSGlassEffectView* const glass = (NSGlassEffectView*)backdrop;

            window.requestCornerRadius(12);
            STD_INSIST(glass.cornerRadius == 12.0);
#if PLT_TEST_SDK_MACOS_27
            if (@available(macOS 27.0, *)) {
                STD_INSIST(glassConcentricFloor(glass) == 12.0);
                // AppKit synthesises a configuration on any glass view on 27;
                // the override states a concentric one, so it is never nil.
                STD_INSIST([glass cornerConfiguration] != nil);
            }
#endif
            // Squaring restores zero - the chord's fold-back half.
            window.requestCornerRadius(0);
            STD_INSIST(glass.cornerRadius == 0.0);
#if PLT_TEST_SDK_MACOS_27
            if (@available(macOS 27.0, *)) {
                STD_INSIST(glassConcentricFloor(glass) == 0.0);
            }
#endif
        }
#endif
        // The frosted pane has no cornerRadius of its own and must survive the
        // toggle untouched: glassBackdrop is nil for blur, so the glass block
        // is skipped and nothing crashes.
        Window& blurWindow = *platform->createWindow(*pool, backdropOptions(Backdrop::Blur, 70));
        NSWindow* const blurNs = nativeCocoaWindow(blurWindow);
        blurWindow.requestCornerRadius(12);
        STD_INSIST(frameBackdrop(blurNs) != nil);
        STD_INSIST(contentIsPltView(blurNs));
    }

    // The construction-time call site: a quick window rounds its glass from
    // WindowOptions::quickCornerRadius without anyone calling the live toggle.
    // The test above drives requestCornerRadius() directly, which would still
    // pass if the constructor's own call were dropped - this pins that one.
    STD_TEST(GlassTakesTheQuickCornerRadiusAtConstruction) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);
        Window& window = *platform->createWindow(*pool, backdropOptions(Backdrop::Glass, 70, 14));
        NSWindow* const ns = nativeCocoaWindow(window);
        NSView* const backdrop = frameBackdrop(ns);
        STD_INSIST(backdrop != nil);
#if PLT_TEST_SDK_MACOS_26
        if (@available(macOS 26.0, *)) {
            STD_INSIST([backdrop isKindOfClass:NSClassFromString(@"PltGlassView")]);
            STD_INSIST(((NSGlassEffectView*)backdrop).cornerRadius == 14.0);
#if PLT_TEST_SDK_MACOS_27
            if (@available(macOS 27.0, *)) {
                STD_INSIST(glassConcentricFloor(backdrop) == 14.0);
            }
#endif
        }
#endif
    }

    // The backdrop stretches with the window: the autoresizing mask is not
    // merely present but honoured, so a resize keeps the pane covering the
    // frame instead of leaving a strip of raw desktop.
    STD_TEST(BackdropResizesWithTheWindow) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);
        Window& window = *platform->createWindow(*pool, backdropOptions(Backdrop::Glass, 70));
        NSWindow* const ns = nativeCocoaWindow(window);
        NSView* const backdrop = frameBackdrop(ns);
        STD_INSIST(backdrop != nil);
        NSView* const frame = ns.contentView.superview;

        [ns setContentSize:NSMakeSize(360, 240)];
        STD_INSIST(NSEqualSizes(backdrop.frame.size, frame.bounds.size));
    }

    // window.contentView stays PltView in every mode - the explicit criterion
    // that keeps the three readers alive. A backdrop that became the content
    // view (the rejected variant C) would move the view the sidebar reads.
    STD_TEST(ContentViewStaysPltViewInEveryMode) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);
        const Backdrop modes[] = {Backdrop::None, Backdrop::Blur, Backdrop::Glass};
        for (const Backdrop mode : modes) {
            Window& window = *platform->createWindow(*pool, backdropOptions(mode, 70));
            NSWindow* const ns = nativeCocoaWindow(window);
            STD_INSIST(contentIsPltView(ns));
            // The backdrop, when present, is a sibling of the content view in
            // the frame - never the content view itself, never its parent.
            NSView* const backdrop = frameBackdrop(ns);
            if (backdrop != nil) {
                STD_INSIST(backdrop != ns.contentView);
                STD_INSIST(backdrop.superview == ns.contentView.superview);
            }
        }
    }

    // Reduce Transparency ON == the window behaves as backgroundOpacity
    // 100: backdrop hidden, Metal layer opaque (render_metal.mm's
    // backgroundOpacity() reads layer.opaque back every frame). Every
    // assertion is relative to the live flag, so the test holds on any
    // machine setting; it fails if the constructor stops applying the
    // flag or the state logic regresses.
    STD_TEST(BackdropAndLayerOpacityFollowReduceTransparency) {
        STD_INSIST(pthread_main_np() != 0);
        auto pool = ObjPool::fromMemory();
        Platform* const platform = createCocoaPlatform(*pool);
        const BOOL reduce = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency;

        const Backdrop modes[] = {Backdrop::Blur, Backdrop::Glass};
        for (const Backdrop mode : modes) {
            Window& window = *platform->createWindow(*pool, backdropOptions(mode, 70));
            NSWindow* const ns = nativeCocoaWindow(window);
            NSView* const backdrop = frameBackdrop(ns);
            STD_INSIST(backdrop != nil);
            STD_INSIST(backdrop.hidden == reduce);
            STD_INSIST(ns.contentView.layer.opaque == reduce);
            STD_INSIST(contentIsPltView(ns));
        }

        Window& opaque = *platform->createWindow(*pool, backdropOptions(Backdrop::Glass, 100));
        NSWindow* const opaqueNs = nativeCocoaWindow(opaque);
        STD_INSIST(frameBackdrop(opaqueNs) == nil);
        STD_INSIST(opaqueNs.contentView.layer.opaque == YES);

        Window& none = *platform->createWindow(*pool, backdropOptions(Backdrop::None, 70));
        NSWindow* const noneNs = nativeCocoaWindow(none);
        STD_INSIST(frameBackdrop(noneNs) == nil);
        STD_INSIST(noneNs.contentView.layer.opaque == reduce);
    }
}
