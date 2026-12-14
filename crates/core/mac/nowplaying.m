// Reads and controls what macOS says is playing, for EdgeMon.
//
// macOS only answers Apple's own programs about this, so EdgeMon has Apple's
// /usr/bin/perl load this small library (see `mac_media.rs`). It uses Apple's
// private MediaRemote framework, which a macOS update could change.
//
// It talks over stdin and stdout: a word in ("get", "toggle", "next" or
// "previous"), a line of JSON out. It ends when stdin closes.

#import <Foundation/Foundation.h>
#include <dlfcn.h>
#include <stdio.h>

// The few parts of MediaRemote used here.
@interface NSObject (EdgeMonMediaRemote)
+ (id)localNowPlayingPlayerPath;
+ (id)localSupportedCommands;
+ (id)localNowPlayingItem;
+ (BOOL)localIsPlaying;
- (id)initWithPlayerPath:(id)path;
- (void)requestNowPlayingItemArtworkOnQueue:(dispatch_queue_t)queue
                                 completion:(void (^)(id, NSError *))completion;
- (id)client;
- (NSString *)bundleIdentifier;
- (NSDictionary *)nowPlayingInfo;
- (NSData *)imageData;
- (int)command;
- (BOOL)isEnabled;
@end

// MediaRemote's numbers for the buttons.
enum { PLAY = 0, PAUSE = 1, TOGGLE = 2, NEXT = 4, PREVIOUS = 5 };

typedef Boolean (*SendCommand)(int, NSDictionary *);

// Pictures bigger than this are left alone.
static const NSUInteger MAX_ART_BYTES = 8 << 20;
// A song with no picture is asked about this many times, then left.
static const int ART_TRIES = 3;

static NSString *text(NSDictionary *info, NSString *key) {
    id value = info[[@"kMRMediaRemoteNowPlayingInfo" stringByAppendingString:key]];
    return [value isKindOfClass:[NSString class]] ? value : nil;
}

static NSData *artwork(Class request, id path) {
    id one = [[request alloc] initWithPlayerPath:path];
    __block NSData *found = nil;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    [one requestNowPlayingItemArtworkOnQueue:dispatch_get_global_queue(QOS_CLASS_UTILITY, 0)
                                  completion:^(id picture, NSError *error) {
        if (picture) found = [picture imageData];
        dispatch_semaphore_signal(done);
    }];
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC)) != 0) {
        return nil;
    }
    return found.length <= MAX_ART_BYTES ? found : nil;
}

static NSDictionary *look(Class request) {
    // The picture last sent, and how often a missing one has been asked for.
    static NSString *sent = nil;
    static NSString *asked = nil;
    static int tries = 0;

    id item = [request localNowPlayingItem];
    NSDictionary *info = [item nowPlayingInfo];
    NSString *title = text(info, @"Title");
    BOOL playing = [request localIsPlaying];
    if (title.length == 0 && !playing) return @{};

    id path = [request localNowPlayingPlayerPath];
    NSString *artist = text(info, @"Artist") ?: @"";
    BOOL previous = NO, next = NO, toggle = NO;
    for (id command in [request localSupportedCommands]) {
        if (![command isEnabled]) continue;
        int number = [command command];
        previous |= number == PREVIOUS;
        next |= number == NEXT;
        toggle |= number == TOGGLE || number == PLAY || number == PAUSE;
    }

    NSString *picture = text(info, @"ArtworkIdentifier")
        ?: [NSString stringWithFormat:@"%@\n%@", title ?: @"", artist];
    NSMutableDictionary *reply = [@{
        @"player": [[path client] bundleIdentifier] ?: @"",
        @"title": title ?: @"",
        @"artist": artist,
        @"playing": @(playing),
        @"previous": @(previous),
        @"next": @(next),
        @"toggle": @(toggle),
        @"art_id": picture,
    } mutableCopy];

    if (![picture isEqualToString:sent]) {
        if (![picture isEqualToString:asked]) {
            asked = picture;
            tries = 0;
        }
        if (tries < ART_TRIES) {
            tries++;
            NSData *data = artwork(request, path);
            if (data.length > 0) {
                reply[@"art"] = [data base64EncodedStringWithOptions:0];
                sent = picture;
            }
        }
    }
    return reply;
}

void edgemon_media(void) {
    @autoreleasepool {
        NSString *framework = @"/System/Library/PrivateFrameworks/MediaRemote.framework";
        [[NSBundle bundleWithPath:framework] load];
        Class request = NSClassFromString(@"MRNowPlayingRequest");
        SendCommand send = (SendCommand)dlsym(RTLD_DEFAULT, "MRMediaRemoteSendCommand");
        if (!request || !send) {
            fprintf(stderr, "edgemon: this macOS no longer has what the music card uses\n");
            return;
        }
        char line[64];
        while (fgets(line, sizeof line, stdin)) {
            @autoreleasepool {
                NSDictionary *reply = @{};
                @try {
                    if (strcmp(line, "get\n") == 0) {
                        reply = look(request);
                    } else if (strcmp(line, "toggle\n") == 0) {
                        send(TOGGLE, nil);
                    } else if (strcmp(line, "next\n") == 0) {
                        send(NEXT, nil);
                    } else if (strcmp(line, "previous\n") == 0) {
                        send(PREVIOUS, nil);
                    }
                } @catch (NSException *problem) {
                    fprintf(stderr, "edgemon: music: %s\n", problem.reason.UTF8String);
                }
                NSData *json = [NSJSONSerialization dataWithJSONObject:reply options:0 error:nil];
                fwrite(json.bytes, 1, json.length, stdout);
                fputc('\n', stdout);
                fflush(stdout);
            }
        }
    }
}
