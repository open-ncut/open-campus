package main

import (
	"context"
	"crypto"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"math/big"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func TestAPNsTokenAndDelivery(t *testing.T) {
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	provider := &apns{key: key, keyID: "key-id", teamID: "team-id", appID: "org.openncut.campus"}
	service := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.ProtoMajor != 2 || r.URL.Path != "/3/device/test-device" || r.Header.Get("apns-topic") != provider.appID {
			t.Error("unexpected APNs request")
		}
		var payload map[string]json.RawMessage
		if err := json.NewDecoder(r.Body).Decode(&payload); err != nil || payload["reason"] == nil || payload["aps"] == nil || payload["text"] != nil {
			t.Error("invalid APNs payload")
		}
		var aps map[string]any
		if err := json.Unmarshal(payload["aps"], &aps); err != nil || aps["mutable-content"] != float64(1) || aps["sound"] != nil || string(payload["openCampus"]) != "true" {
			t.Error("APNs chat delivery should let the native extension choose sound")
		}
		w.WriteHeader(http.StatusGone)
		_, _ = io.WriteString(w, `{"reason":"Unregistered"}`)
	}))
	service.EnableHTTP2 = true
	service.StartTLS()
	defer service.Close()
	provider.origin = service.URL

	jwt, err := provider.authorization(time.Now())
	if err != nil {
		t.Fatal(err)
	}
	head, claims, signature := splitJWT(t, jwt)
	hash := sha256.Sum256([]byte(head + "." + claims))
	if len(signature) != 64 || !ecdsa.Verify(&key.PublicKey, hash[:], new(big.Int).SetBytes(signature[:32]), new(big.Int).SetBytes(signature[32:])) {
		t.Fatal("invalid signature")
	}
	result := provider.send(context.Background(), service.Client(), job{ID: 5, Token: "test-device", Data: map[string]string{"reason": "chat-message"}})
	if result.Result != "invalid_token" {
		t.Fatalf("unexpected APNs result: %+v", result)
	}
}

func splitJWT(t *testing.T, token string) (string, string, []byte) {
	t.Helper()
	parts := strings.Split(token, ".")
	if len(parts) != 3 {
		t.Fatal("malformed JWT")
	}
	signature, err := base64.RawURLEncoding.DecodeString(parts[2])
	if err != nil {
		t.Fatal(err)
	}
	return parts[0], parts[1], signature
}

type roundTripFunc func(*http.Request) (*http.Response, error)

func (f roundTripFunc) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }

func TestFCMAuthenticatesCachesAndRespectsRetryAfter(t *testing.T) {
	key, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatal(err)
	}
	provider := &fcm{key: key, keyID: "key-id", email: "test@example.org", project: "campus", appID: "org.openncut.campus"}
	var authCalls, sendCalls int
	client := &http.Client{Transport: roundTripFunc(func(r *http.Request) (*http.Response, error) {
		if r.URL.String() == fcmOAuthURL {
			authCalls++
			encoded, _ := io.ReadAll(r.Body)
			form, _ := url.ParseQuery(string(encoded))
			head, claims, signature := splitJWT(t, form.Get("assertion"))
			hash := sha256.Sum256([]byte(head + "." + claims))
			if rsa.VerifyPKCS1v15(&key.PublicKey, crypto.SHA256, hash[:], signature) != nil {
				t.Fatal("invalid FCM assertion signature")
			}
			return fakeResponse(200, `{"access_token":"fixture-token","expires_in":3600}`), nil
		}
		if r.URL.Host != "fcm.googleapis.com" || r.Header.Get("Authorization") != "Bearer fixture-token" {
			return nil, fmt.Errorf("unexpected FCM request")
		}
		var payload struct {
			Message struct {
				Data         map[string]string `json:"data"`
				Notification json.RawMessage   `json:"notification"`
				Android      struct {
					Priority string `json:"priority"`
				} `json:"android"`
			} `json:"message"`
		}
		if err := json.NewDecoder(r.Body).Decode(&payload); err != nil ||
			payload.Message.Notification != nil || payload.Message.Android.Priority != "high" ||
			payload.Message.Data["reason"] != "follow" || payload.Message.Data["body"] != `{"reason":"follow"}` {
			t.Error("FCM delivery should preserve app-managed channels and navigation")
		}
		sendCalls++
		if sendCalls == 1 {
			result := fakeResponse(429, `{}`)
			result.Header.Set("Retry-After", "75")
			return result, nil
		}
		return fakeResponse(404, `{"error":{"details":[{"errorCode":"UNREGISTERED"}]}}`), nil
	})}
	job := job{ID: 1, Token: "fixture", Data: map[string]string{"reason": "follow"}}
	if result := provider.send(context.Background(), client, job); result != (delivery{Result: "retry", RetryAfter: 75}) {
		t.Fatalf("unexpected retry: %+v", result)
	}
	if result := provider.send(context.Background(), client, job); result.Result != "invalid_token" || authCalls != 1 {
		t.Fatalf("unexpected FCM result: %+v, auth calls=%d", result, authCalls)
	}
}

func fakeResponse(status int, body string) *http.Response {
	return &http.Response{StatusCode: status, Header: make(http.Header), Body: io.NopCloser(strings.NewReader(body))}
}

func TestLoopbackWorkQueueEndpoint(t *testing.T) {
	for _, valid := range []string{"http://127.0.0.1:3000", "http://[::1]:3000/"} {
		if !loopbackBackend(valid) {
			t.Errorf("loopback rejected: %s", valid)
		}
	}
	for _, invalid := range []string{"http://localhost", "http://127.0.0.1@example.org", "http://127.0.0.1/?", "http://127.0.0.1/internal", "https://example.org"} {
		if loopbackBackend(invalid) {
			t.Errorf("invalid backend accepted: %s", invalid)
		}
	}
}

func TestValidWorkerToken(t *testing.T) {
	base31 := strings.Repeat("a", 31)
	if validWorkerToken(base31) {
		t.Fatal("expected 31-byte token to be rejected")
	}
	if !validWorkerToken("!" + strings.Repeat("A", 30) + "~") {
		t.Fatal("expected 32-byte ASCII graphic boundary token (0x21..0x7e) to be accepted")
	}
	for _, bad := range []string{
		base31 + " ",
		base31 + "\t",
		base31 + "\n",
		base31 + "\r",
		base31 + "\x00",
		base31 + "\x1f",
		base31 + "\x20",
		base31 + "\x7f",
		base31 + "\x80",
		base31 + "中",
	} {
		if validWorkerToken(bad) {
			t.Errorf("expected invalid worker token %q to be rejected", bad)
		}
	}
}

func TestIsChatReasonAndFallbackBody(t *testing.T) {
	for _, reason := range []string{
		"chat-message",
		"chat-reaction",
		"chat-added-to-group",
		"chat-removed-from-group",
		"chat-join-request-rejected",
	} {
		if !isChatReason(reason) {
			t.Errorf("expected %q to be recognized as chat reason", reason)
		}
		if got := body(job{Data: map[string]string{"reason": reason}}); got != "你有一条新消息" {
			t.Errorf("unexpected fallback body for %q: %q", reason, got)
		}
	}
	for _, reason := range []string{"", "chat", "follow", "mention", "system-notice"} {
		if isChatReason(reason) {
			t.Errorf("expected %q not to be recognized as chat reason", reason)
		}
		if got := body(job{Data: map[string]string{"reason": reason}}); got != "你有一条新通知" {
			t.Errorf("unexpected fallback body for %q: %q", reason, got)
		}
	}
}

type demoProvider struct {
	currentJob job
}

func (*demoProvider) platform() string { return "android" }

func (p *demoProvider) send(_ context.Context, _ *http.Client, j job) delivery {
	p.currentJob = j
	return delivery{Result: "sent"}
}

func TestRelayOnlyAcknowledgesItsLease(t *testing.T) {
	const credential = "local-test-worker-token"
	var served, acked atomic.Bool
	upstream := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+credential {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		var payload map[string]any
		if err := json.NewDecoder(r.Body).Decode(&payload); err != nil {
			t.Error(err)
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		switch r.URL.Path {
		case "/internal/push/lease":
			if payload["platform"] != "android" || payload["app_id"] != "org.openncut.campus" {
				t.Error("incorrect platform or application")
			}
			if served.Swap(true) {
				_, _ = io.WriteString(w, "null")
				return
			}
			_, _ = io.WriteString(w, `{"id":1,"lease":"current-worker","token":"fixture-token","data":{"reason":"follow"}}`)
		case "/internal/push/finish":
			acked.Store(payload["id"] == float64(1) && payload["lease"] == "current-worker" && payload["result"] == "sent")
			w.WriteHeader(http.StatusNoContent)
		default:
			w.WriteHeader(http.StatusNotFound)
		}
	}))
	defer upstream.Close()
	provider := &demoProvider{}
	stream := relay{client: upstream.Client(), backend: upstream.URL, token: credential, appID: "org.openncut.campus"}
	if worked, err := stream.deliverOne(context.Background(), provider); err != nil || !worked {
		t.Fatalf("delivery failed: %v", err)
	}
	if worked, err := stream.deliverOne(context.Background(), provider); err != nil || worked {
		t.Fatalf("expected an empty queue: %v", err)
	}
	if !acked.Load() || provider.currentJob.Token != "fixture-token" {
		t.Fatal("the relay did not forward and acknowledge the owned lease")
	}
}

func TestSystemNoticeDisplayInAPNsAndFCM(t *testing.T) {
	notice := job{
		ID:    9,
		Token: "test-device",
		Data: map[string]string{
			"reason":       "system-notice",
			"title":        "校园喵同步恢复通知",
			"body":         "同步服务已恢复正常。",
			"level":        "info",
			"url":          "https://open.oak.md/notices/1",
			"recipientDid": "did:plc:alice",
		},
	}

	if got := title(notice); got != "校园喵同步恢复通知" {
		t.Fatalf("unexpected notice title: %q", got)
	}
	if got := body(notice); got != "同步服务已恢复正常。" {
		t.Fatalf("unexpected notice body: %q", got)
	}
	if got := title(job{Data: map[string]string{"reason": "follow"}}); got != "Open Campus" {
		t.Fatalf("unexpected default title: %q", got)
	}
	if got := body(job{Data: map[string]string{"reason": "chat-message"}}); got != "你有一条新消息" {
		t.Fatalf("unexpected chat body: %q", got)
	}
	if got := body(job{Data: map[string]string{"reason": "follow"}}); got != "你有一条新通知" {
		t.Fatalf("unexpected default body: %q", got)
	}

	apnsKey, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	apnsProvider := &apns{key: apnsKey, keyID: "key-id", teamID: "team-id", appID: "org.openncut.campus"}
	apnsServer := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var payload map[string]json.RawMessage
		if err := json.NewDecoder(r.Body).Decode(&payload); err != nil {
			t.Fatalf("decode APNs payload: %v", err)
		}
		var aps struct {
			Alert map[string]string `json:"alert"`
			Sound string            `json:"sound"`
		}
		if err := json.Unmarshal(payload["aps"], &aps); err != nil {
			t.Fatalf("decode aps: %v", err)
		}
		if aps.Alert["title"] != "校园喵同步恢复通知" || aps.Alert["body"] != "同步服务已恢复正常。" || aps.Sound != "default" {
			t.Errorf("unexpected APNs aps: %+v", aps)
		}
		w.WriteHeader(http.StatusOK)
	}))
	apnsServer.EnableHTTP2 = true
	apnsServer.StartTLS()
	defer apnsServer.Close()
	apnsProvider.origin = apnsServer.URL
	if result := apnsProvider.send(context.Background(), apnsServer.Client(), notice); result.Result != "sent" {
		t.Fatalf("unexpected APNs result: %+v", result)
	}

	fcmKey, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatal(err)
	}
	fcmProvider := &fcm{key: fcmKey, keyID: "key-id", email: "test@example.org", project: "campus", appID: "org.openncut.campus"}
	fcmClient := &http.Client{Transport: roundTripFunc(func(r *http.Request) (*http.Response, error) {
		if r.URL.String() == fcmOAuthURL {
			return fakeResponse(200, `{"access_token":"fixture-token","expires_in":3600}`), nil
		}
		var payload struct {
			Message struct {
				Data         map[string]string `json:"data"`
				Notification json.RawMessage   `json:"notification"`
			} `json:"message"`
		}
		if err := json.NewDecoder(r.Body).Decode(&payload); err != nil {
			t.Fatalf("decode FCM payload: %v", err)
		}
		if payload.Message.Notification != nil {
			t.Error("FCM should remain a data-only message")
		}
		if payload.Message.Data["title"] != "校园喵同步恢复通知" ||
			payload.Message.Data["message"] != "同步服务已恢复正常。" ||
			payload.Message.Data["reason"] != "system-notice" ||
			payload.Message.Data["openCampus"] != "true" {
			t.Errorf("unexpected FCM data: %+v", payload.Message.Data)
		}
		var nav map[string]string
		if err := json.Unmarshal([]byte(payload.Message.Data["body"]), &nav); err != nil {
			t.Fatalf("decode FCM navigation body: %v", err)
		}
		if nav["reason"] != "system-notice" || nav["title"] != "校园喵同步恢复通知" || nav["url"] != "https://open.oak.md/notices/1" {
			t.Errorf("unexpected FCM navigation payload: %+v", nav)
		}
		return fakeResponse(200, `{"name":"projects/campus/messages/1"}`), nil
	})}
	if result := fcmProvider.send(context.Background(), fcmClient, notice); result.Result != "sent" {
		t.Fatalf("unexpected FCM result: %+v", result)
	}
}
