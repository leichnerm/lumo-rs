#import <AVFoundation/AVFoundation.h>

using AddDevice = void (*)(void*, int, const char*);
using AddMode = void (*)(void*, int, int, int, double, double);

static NSArray<AVCaptureDevice*>* ordered_devices() {
    NSArray<AVCaptureDevice*>* devices = [[AVCaptureDevice devicesWithMediaType:AVMediaTypeVideo]
        arrayByAddingObjectsFromArray:[AVCaptureDevice devicesWithMediaType:AVMediaTypeMuxed]];
    return [devices sortedArrayUsingComparator:^NSComparisonResult(AVCaptureDevice* a, AVCaptureDevice* b) {
        return [a.uniqueID compare:b.uniqueID];
    }];
}

extern "C" int lumo_camera_permission(int index) {
    @autoreleasepool {
        if (index < 0 || static_cast<NSUInteger>(index) >= ordered_devices().count) return -2;
        const auto status = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
        if (status == AVAuthorizationStatusAuthorized) return 1;
        if (status == AVAuthorizationStatusNotDetermined) {
            [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo completionHandler:^(BOOL) {}];
            return 0;
        }
        return -1;
    }
}

extern "C" void lumo_devices(void* context, AddDevice add_device, AddMode add_mode) {
    @autoreleasepool {
        NSArray<AVCaptureDevice*>* devices = ordered_devices();
        for (NSUInteger index = 0; index < devices.count && index < 32; ++index) {
            AVCaptureDevice* device = devices[index];
            add_device(context, static_cast<int>(index), device.localizedName.UTF8String);
            for (AVCaptureDeviceFormat* format in device.formats) {
                const auto size = CMVideoFormatDescriptionGetDimensions(format.formatDescription);
                for (AVFrameRateRange* range in format.videoSupportedFrameRateRanges) {
                    add_mode(context, static_cast<int>(index), size.width, size.height,
                             range.minFrameRate, range.maxFrameRate);
                }
            }
        }
    }
}
