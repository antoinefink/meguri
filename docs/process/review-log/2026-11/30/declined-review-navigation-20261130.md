# Declined Review navigation

Starting commit `7ea8c9f663ac96a51de14b4680cf2d101a4119c7`.
Scope is `render/media-serving` M7 and `render/card-behaviors` B3.

Review waits for the navigation returned by WebKit to load its card
document. When WebKit returns nil, the continuation has no navigation
to track and Review could stay in its loading state. The
page now clears pending root admission and sends the existing update
failure to its callers. The normal Review startup handler receives that
error. [WebKit load API](https://developer.apple.com/documentation/webkit/wkwebview/load%28_%3A%29-5siv6)

The test injects a WebKit view that declines the root request. On
unchanged production code the test reached its five-second deadline
(`swift-test/20261130T144349Z-82239`). With the fix the same test received
the update failure in 15 ms. A second load received the cached failure
after one total request. The normal WebKit load-and-reveal test passed
in the same run (`swift-test/20261130T144441Z-84010`). These tests cover
the declined-load behavior and a successful control. The frequency of
declined Review navigation in the app is unknown.

The implementation and test come from `cleanroom/20261130T144150Z-81464`
and session `s-20261130T144128Z-b7b7fd93`. Independent reviewer
`field_editor_final_review` classified the complete session record as
public. Verified SHA-256
`c89ca46bb14f737303a65c83dac8ee3482ff34870a922941c6f7eb8c5dbf1a0b`.
The [verification register](../../../verification-status.md) retains the
pending full integration gate.
