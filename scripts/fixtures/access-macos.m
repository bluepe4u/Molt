// Read only this test process's NSView hierarchy. No global AX or input APIs.
#import <AppKit/AppKit.h>

static void inspect(id node, NSString *folder, unsigned depth, unsigned *found, id *deny) {
    if (!node || depth > 48) return;
    NSString *role = [node respondsToSelector:@selector(accessibilityRole)] ? [node accessibilityRole] : nil;
    NSString *title = [node respondsToSelector:@selector(accessibilityTitle)] ? [node accessibilityTitle] : nil;
    NSString *label = [node respondsToSelector:@selector(accessibilityLabel)] ? [node accessibilityLabel] : nil;
    id value = [node respondsToSelector:@selector(accessibilityValue)] ? [node accessibilityValue] : nil;
    for (id text in @[title ?: @"", label ?: @"", value ?: @""]) {
        if (![text isKindOfClass:[NSString class]]) continue;
        if ([text isEqualToString:@"Run this command?"]) *found |= 1;
        if ([text isEqualToString:@"/bin/bash   ·   17 s limit"]) *found |= 2;
        if ([text isEqualToString:folder]) *found |= 4;
        if ([text isEqualToString:@"echo '**literal**'"]) *found |= 8;
        if ([role isEqualToString:NSAccessibilityButtonRole]) {
            if ([text isEqualToString:@"Run once"]) *found |= 16;
            if ([text isEqualToString:@"Deny"]) { *found |= 32; *deny = node; }
        }
    }
    if ([node respondsToSelector:@selector(accessibilityChildren)]) {
        for (id child in [node accessibilityChildren]) inspect(child, folder, depth + 1, found, deny);
    }
}

unsigned check_review(const char *path) {
    unsigned found = 0;
    id deny = nil;
    // A smoke test may run behind another window. Inspect only this process,
    // and require all review fields to be in the same visible window.
    NSWindow *review = nil;
    for (NSWindow *window in NSApp.windows) {
        if (!window.isVisible) continue;
        found = 0;
        deny = nil;
        inspect(window.contentView, [NSString stringWithUTF8String:path], 0, &found, &deny);
        if (found == 63) { review = window; break; }
    }
    if (found == 63 && [deny respondsToSelector:@selector(accessibilityPerformPress)]
        && [deny accessibilityPerformPress]) {
        fprintf(stderr, "AppKit display scale: %.2fx\n", review.backingScaleFactor);
        found |= 64;
    }
    return found;
}
