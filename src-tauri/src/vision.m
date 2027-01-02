#import <Foundation/Foundation.h>
#import <Vision/Vision.h>
#include <string.h>

// Keep Vision and its autoreleased objects on a worker. The PNG is copied
// before dispatch so even a timed-out request never borrows Rust memory.
char *tinybar_recognize_png(const unsigned char *bytes, size_t length) {
    @autoreleasepool {
        if (@available(macOS 10.15, *)) {
            NSData *image = [NSData dataWithBytes:bytes length:length];
            VNRecognizeTextRequest *request = [[VNRecognizeTextRequest alloc] init];
            request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
            request.usesLanguageCorrection = YES;
            request.recognitionLanguages = @[@"ru-RU", @"en-US"];
            dispatch_semaphore_t done = dispatch_semaphore_create(0);
            __block NSString *text = nil;
            dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
                @autoreleasepool {
                    VNImageRequestHandler *handler =
                        [[VNImageRequestHandler alloc] initWithData:image options:@{}];
                    if ([handler performRequests:@[request] error:NULL]) {
                        NSMutableArray<NSString *> *lines = [NSMutableArray array];
                        for (VNRecognizedTextObservation *observation in request.results) {
                            NSString *line = [observation topCandidates:1].firstObject.string;
                            if (line.length) [lines addObject:line];
                        }
                        text = [lines componentsJoinedByString:@"\n"];
                    }
                    dispatch_semaphore_signal(done);
                }
            });
            if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 30 * NSEC_PER_SEC))) {
                [request cancel];
                return NULL;
            }
            const char *utf8 = text.UTF8String;
            return utf8 ? strdup(utf8) : NULL;
        }
        return NULL;
    }
}
