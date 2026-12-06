// The host of the engine's view in the window on macOS: a native module of Node (Node-API) that
// Electron's main process loads (electron/main.cjs, hostView). The engine draws the viewer into a
// layer of a context of Core Animation of its own, and `view.attach` answers that context's number
// (`ca_context`, "The view" in engine/PROTOCOL.md). Here a `CALayerHost` of that number is laid
// over the page, one for each monitor, and the window server shows the engine's layer there: no
// frame passes through this process, and nothing is done here for each frame.
//
// - The hosts lie in a view of their own over the window's content: flipped, so that they lie at
//   its top left corner with coordinates going down, as the page measures; answering no hit test,
//   so that every click stays the page's; and above the layers that Chromium lays for the page in
//   the content's own layer.
// - Each host is scaled by the inverse of the window's backing scale factor, and again whenever
//   the window changes it: the engine lays its layer in device pixels, the page's
//   `devicePixelRatio` times its CSS pixels, and each of its pixels is one of the screen.
// - `CALayerHost` is a private class of QuartzCore: the one with which Chromium shows the pictures
//   of its GPU process in the window of its browser.
// - What the screen of the window says of its extended dynamic range is read here too, for the
//   engine, which runs no AppKit (`view.screen`): `NSScreen` is read on the main thread only.
//
// Built by scripts/build-view-host.mjs into build/view-host/view_host.node; macOS only.
//
//   host(handle, monitor, context)  show the context `context` for `monitor`, over the page of
//                                   the window whose `getNativeWindowHandle()` is `handle`
//   unhost(handle, monitor)         show nothing more for `monitor`
//   screen(handle)                  what the screen of that window says of its extended dynamic
//                                   range, `{current, potential, reference}` (multiples of its
//                                   white of SDR), or null where the window is on no screen

#define NAPI_VERSION 8

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#include <node_api.h>
#include <string.h>

/** What is used of `CALayerHost`, found by its name. */
@protocol ColumbinaLayerHost
@property uint32_t contextId;
@end

/** Above what Chromium lays in the layer of the window's content (the page), which is at 0. */
static const CGFloat ABOVE_THE_PAGE = 1000;

/** The view of the hosts, over the whole content of the window. */
@interface ColumbinaViewHolder : NSView
- (void)host:(NSString *)monitor context:(uint32_t)context;
- (void)unhost:(NSString *)monitor;
@end

@implementation ColumbinaViewHolder {
  NSMutableDictionary<NSString *, CALayer<ColumbinaLayerHost> *> *_hosts;
}

- (instancetype)initWithFrame:(NSRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _hosts = [NSMutableDictionary dictionary];
    self.wantsLayer = YES;
    self.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
  }
  return self;
}

// The hosts lie from the top left corner, going down, as the page lays the viewer.
- (BOOL)isFlipped {
  return YES;
}

// Every click, wheel and drag goes to the page beneath.
- (NSView *)hitTest:(NSPoint)point {
  return nil;
}

- (BOOL)acceptsFirstResponder {
  return NO;
}

- (CATransform3D)scale {
  CGFloat factor = self.window.backingScaleFactor;
  if (!(factor > 0)) factor = 1;
  return CATransform3DMakeScale(1 / factor, 1 / factor, 1);
}

// The window went to a screen of another scale, or the screen changed its own.
- (void)viewDidChangeBackingProperties {
  [super viewDidChangeBackingProperties];
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  for (CALayer *host in _hosts.allValues) host.transform = [self scale];
  [CATransaction commit];
}

- (void)host:(NSString *)monitor context:(uint32_t)context {
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  self.layer.zPosition = ABOVE_THE_PAGE;
  CALayer<ColumbinaLayerHost> *host = _hosts[monitor];
  if (host == nil) {
    host = [NSClassFromString(@"CALayerHost") layer];
    host.anchorPoint = CGPointZero;
    host.position = CGPointZero;
    [self.layer addSublayer:host];
    _hosts[monitor] = host;
  }
  host.contextId = context;
  host.transform = [self scale];
  [CATransaction commit];
}

- (void)unhost:(NSString *)monitor {
  CALayer *host = _hosts[monitor];
  if (host == nil) return;
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  [host removeFromSuperlayer];
  [CATransaction commit];
  [_hosts removeObjectForKey:monitor];
}

@end

/** Throw `message` in JavaScript, and answer nothing. */
static napi_value thrown(napi_env env, const char *message) {
  napi_throw_error(env, NULL, message);
  return NULL;
}

/** The content view of the window whose handle is the Buffer `value` (an `NSView *`), or nil. */
static NSView *contentOf(napi_env env, napi_value value) {
  bool buffer = false;
  if (napi_is_buffer(env, value, &buffer) != napi_ok || !buffer) return nil;
  void *data = NULL;
  size_t length = 0;
  if (napi_get_buffer_info(env, value, &data, &length) != napi_ok || length < sizeof(void *)) return nil;
  void *pointer = NULL;
  memcpy(&pointer, data, sizeof pointer);
  if (pointer == NULL) return nil;
  id object = (__bridge id)pointer;
  return [object isKindOfClass:[NSView class]] ? object : nil;
}

/** The monitor named by the string `value`: `source` or `timeline`, or nil. */
static NSString *monitorOf(napi_env env, napi_value value) {
  char name[16] = {0};
  size_t length = 0;
  if (napi_get_value_string_utf8(env, value, name, sizeof name, &length) != napi_ok) return nil;
  NSString *monitor = [NSString stringWithUTF8String:name];
  return [monitor isEqualToString:@"source"] || [monitor isEqualToString:@"timeline"] ? monitor : nil;
}

/** The holder in `content`, made over it if there is none and `make`; kept above its other views. */
static ColumbinaViewHolder *holderIn(NSView *content, BOOL make) {
  ColumbinaViewHolder *holder = nil;
  for (NSView *view in content.subviews) {
    if ([view isKindOfClass:[ColumbinaViewHolder class]]) holder = (ColumbinaViewHolder *)view;
  }
  if (holder == nil && !make) return nil;
  if (holder == nil) holder = [[ColumbinaViewHolder alloc] initWithFrame:content.bounds];
  // Added, or put back on top of what was added since (a view of the page's, of the devtools).
  if (content.subviews.lastObject != holder) [content addSubview:holder positioned:NSWindowAbove relativeTo:nil];
  return holder;
}

static napi_value Host(napi_env env, napi_callback_info info) {
  if (![NSThread isMainThread]) return thrown(env, "The view is hosted on the main thread only.");
  size_t count = 3;
  napi_value given[3];
  if (napi_get_cb_info(env, info, &count, given, NULL, NULL) != napi_ok || count < 3) {
    return thrown(env, "host(handle, monitor, context) takes three arguments.");
  }
  NSView *content = contentOf(env, given[0]);
  if (content == nil) return thrown(env, "The handle is not of a view of this process.");
  NSString *monitor = monitorOf(env, given[1]);
  if (monitor == nil) return thrown(env, "A monitor is source or timeline.");
  uint32_t context = 0;
  if (napi_get_value_uint32(env, given[2], &context) != napi_ok || context == 0) {
    return thrown(env, "The context of the view is a number other than 0.");
  }
  if (NSClassFromString(@"CALayerHost") == nil) return thrown(env, "This macOS has no CALayerHost.");
  [holderIn(content, YES) host:monitor context:context];
  return NULL;
}

static napi_value Unhost(napi_env env, napi_callback_info info) {
  if (![NSThread isMainThread]) return thrown(env, "The view is hosted on the main thread only.");
  size_t count = 2;
  napi_value given[2];
  if (napi_get_cb_info(env, info, &count, given, NULL, NULL) != napi_ok || count < 2) {
    return thrown(env, "unhost(handle, monitor) takes two arguments.");
  }
  NSView *content = contentOf(env, given[0]);
  if (content == nil) return thrown(env, "The handle is not of a view of this process.");
  NSString *monitor = monitorOf(env, given[1]);
  if (monitor == nil) return thrown(env, "A monitor is source or timeline.");
  [holderIn(content, NO) unhost:monitor];
  return NULL;
}

/** Set `name` of `object` to the number `value`; whether it could be. */
static bool setNumber(napi_env env, napi_value object, const char *name, double value) {
  napi_value number = NULL;
  return napi_create_double(env, value, &number) == napi_ok && napi_set_named_property(env, object, name, number) == napi_ok;
}

// What the screen of the window says of its extended dynamic range: how bright a colour may be
// now (1 until a layer on it asks for EDR, then as much as its brightness leaves), at most, and in
// the reference mode that it is set to (0 outside one), each a multiple of its white of SDR.
static napi_value Screen(napi_env env, napi_callback_info info) {
  if (![NSThread isMainThread]) return thrown(env, "The screen is read on the main thread only.");
  size_t count = 1;
  napi_value given[1];
  if (napi_get_cb_info(env, info, &count, given, NULL, NULL) != napi_ok || count < 1) {
    return thrown(env, "screen(handle) takes one argument.");
  }
  NSView *content = contentOf(env, given[0]);
  if (content == nil) return thrown(env, "The handle is not of a view of this process.");
  NSScreen *screen = content.window.screen;
  napi_value result = NULL;
  if (screen == nil) {
    napi_get_null(env, &result);
    return result;
  }
  if (napi_create_object(env, &result) != napi_ok
      || !setNumber(env, result, "current", screen.maximumExtendedDynamicRangeColorComponentValue)
      || !setNumber(env, result, "potential", screen.maximumPotentialExtendedDynamicRangeColorComponentValue)
      || !setNumber(env, result, "reference", screen.maximumReferenceExtendedDynamicRangeColorComponentValue)) {
    return thrown(env, "What the screen says could not be told.");
  }
  return result;
}

NAPI_MODULE_INIT() {
  napi_property_descriptor properties[] = {
    {"host", NULL, Host, NULL, NULL, NULL, napi_default, NULL},
    {"unhost", NULL, Unhost, NULL, NULL, NULL, napi_default, NULL},
    {"screen", NULL, Screen, NULL, NULL, NULL, napi_default, NULL},
  };
  if (napi_define_properties(env, exports, 3, properties) != napi_ok) return NULL;
  return exports;
}
