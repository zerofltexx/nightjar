// Nightjar's Top Shelf extension: the row above Nightjar's icon on the Apple TV Home screen. It
// shows the games played on each PC, as the app last wrote them (`desktop/src/top_shelf.rs`) into
// the App Group the two share, and a card opens the game's `nightjar://play` link.
//
// Built by `package-ios.py --tvos` into Nightjar.app/PlugIns/TopShelf.appex.

#import <Foundation/Foundation.h>
#import <TVServices/TVServices.h>

@interface NJTopShelfProvider : TVTopShelfContentProvider
@end

// The App Group, found as the app finds it (`nj_tv_app_group` in ios_bridge.m): the extension's
// bundle id is the app's with `.TopShelf` appended, and its own provisioning profile lists the group.
static NSString *NJAppGroup(void) {
    NSString *own = NSBundle.mainBundle.bundleIdentifier ?: @"";
    NSString *app = [own stringByDeletingPathExtension];
    NSString *base = [@"group." stringByAppendingString:app];
    NSString *path = [NSBundle.mainBundle pathForResource:@"embedded" ofType:@"mobileprovision"];
    NSData *profile = path ? [NSData dataWithContentsOfFile:path] : nil;
    if (!profile) {
        return base;
    }
    NSRange start = [profile rangeOfData:[@"<?xml" dataUsingEncoding:NSASCIIStringEncoding] options:0 range:NSMakeRange(0, profile.length)];
    if (start.location == NSNotFound) {
        return base;
    }
    NSRange end = [profile rangeOfData:[@"</plist>" dataUsingEncoding:NSASCIIStringEncoding] options:0 range:NSMakeRange(start.location, profile.length - start.location)];
    if (end.location == NSNotFound) {
        return base;
    }
    NSData *xml = [profile subdataWithRange:NSMakeRange(start.location, NSMaxRange(end) - start.location)];
    id plist = [NSPropertyListSerialization propertyListWithData:xml options:NSPropertyListImmutable format:NULL error:NULL];
    if (![plist isKindOfClass:NSDictionary.class]) {
        return base;
    }
    id entitlements = plist[@"Entitlements"];
    id groups = [entitlements isKindOfClass:NSDictionary.class] ? entitlements[@"com.apple.security.application-groups"] : nil;
    id teams = plist[@"TeamIdentifier"];
    id team = [teams isKindOfClass:NSArray.class] ? [teams firstObject] : nil;
    NSString *teamGroup = [team isKindOfClass:NSString.class] ? [NSString stringWithFormat:@"%@.%@", base, team] : nil;
    NSArray *listed = [groups isKindOfClass:NSArray.class] ? groups : @[];
    return [listed containsObject:base] || !teamGroup || ![listed containsObject:teamGroup] ? base : teamGroup;
}

static NSString *NJString(id value) {
    return [value isKindOfClass:NSString.class] ? value : nil;
}

@implementation NJTopShelfProvider

- (void)loadTopShelfContentWithCompletionHandler:(void (^)(id<TVTopShelfContent> _Nullable))completionHandler {
    NSURL *group = [NSFileManager.defaultManager containerURLForSecurityApplicationGroupIdentifier:NJAppGroup()];
    NSURL *dir = [group URLByAppendingPathComponent:@"Library/Caches/TopShelf" isDirectory:YES];
    NSData *json = dir ? [NSData dataWithContentsOfURL:[dir URLByAppendingPathComponent:@"shelf.json"]] : nil;
    id shelf = json ? [NSJSONSerialization JSONObjectWithData:json options:0 error:NULL] : nil;
    id sections = [shelf isKindOfClass:NSDictionary.class] ? shelf[@"sections"] : nil;

    NSMutableArray<TVTopShelfItemCollection<TVTopShelfSectionedItem *> *> *collections = [NSMutableArray array];
    for (id section in [sections isKindOfClass:NSArray.class] ? sections : @[]) {
        if (![section isKindOfClass:NSDictionary.class]) {
            continue;
        }
        NSMutableArray<TVTopShelfSectionedItem *> *items = [NSMutableArray array];
        id games = section[@"items"];
        for (id game in [games isKindOfClass:NSArray.class] ? games : @[]) {
            if (![game isKindOfClass:NSDictionary.class]) {
                continue;
            }
            NSString *link = NJString(game[@"url"]);
            NSURL *url = link ? [NSURL URLWithString:link] : nil;
            if (!url) {
                continue;
            }
            TVTopShelfSectionedItem *item = [[TVTopShelfSectionedItem alloc] initWithIdentifier:link];
            item.title = NJString(game[@"title"]) ?: @"";
            item.imageShape = TVTopShelfSectionedItemImageShapePoster;
            NSString *image = NJString(game[@"image"]);
            if (image.length > 0) {
                [item setImageURL:[dir URLByAppendingPathComponent:image]
                        forTraits:TVTopShelfItemImageTraitScreenScale1x | TVTopShelfItemImageTraitScreenScale2x];
            }
            item.playAction = [[TVTopShelfAction alloc] initWithURL:url];
            item.displayAction = [[TVTopShelfAction alloc] initWithURL:url];
            [items addObject:item];
        }
        if (items.count == 0) {
            continue;
        }
        TVTopShelfItemCollection<TVTopShelfSectionedItem *> *collection = [[TVTopShelfItemCollection alloc] initWithItems:items];
        collection.title = NJString(section[@"title"]) ?: @"";
        [collections addObject:collection];
    }
    // Nothing played yet: the Home screen shows the app's static Top Shelf image instead.
    completionHandler(collections.count > 0 ? [[TVTopShelfSectionedContent alloc] initWithSections:collections] : nil);
}

@end
