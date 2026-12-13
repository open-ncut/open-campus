package main

import (
	"bytes"
	"context"
	"crypto"
	"crypto/ecdsa"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/x509"
	"encoding/base64"
	"encoding/json"
	"encoding/pem"
	"errors"
	"io"
	"net/http"
	"net/url"
	"os"
	"strconv"
	"strings"
	"time"
)

const fcmOAuthURL = "https://oauth2.googleapis.com/token"

type apns struct {
	key       *ecdsa.PrivateKey
	keyID     string
	teamID    string
	appID     string
	origin    string
	jwt       string
	refreshAt time.Time
}

type fcm struct {
	key       *rsa.PrivateKey
	keyID     string
	email     string
	project   string
	appID     string
	token     string
	refreshAt time.Time
}

func loadProviders(appID string) ([]provider, error) {
	var result []provider
	if path := os.Getenv("OPEN_CAMPUS_APNS_KEY_FILE"); path != "" {
		key, err := readKeyFile(path)
		if err != nil {
			return nil, errors.New("could not read the APNs private key")
		}
		signer, ok := key.(*ecdsa.PrivateKey)
		if !ok || signer.Curve.Params().BitSize != 256 {
			return nil, errors.New("the APNs key must be a PKCS#8 P-256 key")
		}
		keyID, teamID := os.Getenv("OPEN_CAMPUS_APNS_KEY_ID"), os.Getenv("OPEN_CAMPUS_APNS_TEAM_ID")
		if !validIdentifier(keyID) || !validIdentifier(teamID) {
			return nil, errors.New("set the APNs key ID and Apple team ID")
		}
		origin := "https://api.push.apple.com"
		if os.Getenv("OPEN_CAMPUS_APNS_SANDBOX") == "true" {
			origin = "https://api.sandbox.push.apple.com"
		}
		result = append(result, &apns{key: signer, keyID: keyID, teamID: teamID, appID: appID, origin: origin})
	}
	if path := os.Getenv("OPEN_CAMPUS_FCM_SERVICE_ACCOUNT"); path != "" {
		google, err := loadFCM(path, appID)
		if err != nil {
			return nil, err
		}
		result = append(result, google)
	}
	return result, nil
}

func readKeyFile(path string) (any, error) {
	contents, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	return pemKey(contents)
}

func pemKey(contents []byte) (any, error) {
	block, _ := pem.Decode(contents)
	if block == nil || block.Type != "PRIVATE KEY" {
		return nil, errors.New("expected a PKCS#8 PEM private key")
	}
	return x509.ParsePKCS8PrivateKey(block.Bytes)
}

func loadFCM(path, appID string) (*fcm, error) {
	contents, err := os.ReadFile(path)
	if err != nil {
		return nil, errors.New("could not read the FCM service account file")
	}
	var account struct {
		Type       string `json:"type"`
		Email      string `json:"client_email"`
		Project    string `json:"project_id"`
		PrivateKey string `json:"private_key"`
		KeyID      string `json:"private_key_id"`
	}
	if json.Unmarshal(contents, &account) != nil || account.Type != "service_account" || account.Email == "" ||
		!validIdentifier(account.Project) || !validIdentifier(account.KeyID) {
		return nil, errors.New("invalid FCM service account")
	}
	key, err := pemKey([]byte(account.PrivateKey))
	signer, ok := key.(*rsa.PrivateKey)
	if err != nil || !ok || signer.N.BitLen() < 2048 {
		return nil, errors.New("the FCM service account needs a 2048-bit or stronger RSA key")
	}
	return &fcm{key: signer, keyID: account.KeyID, email: account.Email, project: account.Project, appID: appID}, nil
}

func signJWT(header, claims any, sign func([]byte) ([]byte, error)) (string, error) {
	headerJSON, err := json.Marshal(header)
	if err != nil {
		return "", err
	}
	claimJSON, err := json.Marshal(claims)
	if err != nil {
		return "", err
	}
	unsigned := base64.RawURLEncoding.EncodeToString(headerJSON) + "." + base64.RawURLEncoding.EncodeToString(claimJSON)
	digest := sha256.Sum256([]byte(unsigned))
	signature, err := sign(digest[:])
	if err != nil {
		return "", err
	}
	return unsigned + "." + base64.RawURLEncoding.EncodeToString(signature), nil
}

func (*apns) platform() string { return "ios" }

func (p *apns) authorization(now time.Time) (string, error) {
	if now.Before(p.refreshAt) {
		return p.jwt, nil
	}
	jwt, err := signJWT(map[string]string{"alg": "ES256", "kid": p.keyID},
		map[string]any{"iss": p.teamID, "iat": now.Unix()}, func(hash []byte) ([]byte, error) {
			r, s, err := ecdsa.Sign(rand.Reader, p.key, hash)
			if err != nil {
				return nil, err
			}
			signature := make([]byte, 64)
			r.FillBytes(signature[:32])
			s.FillBytes(signature[32:])
			return signature, nil
		})
	if err == nil {
		p.jwt, p.refreshAt = jwt, now.Add(45*time.Minute)
	}
	return jwt, err
}

func (p *apns) send(ctx context.Context, client *http.Client, j job) delivery {
	now := time.Now()
	token, err := p.authorization(now)
	if err != nil {
		return delivery{Result: "retry"}
	}
	payload := make(map[string]any, len(j.Data)+1)
	for key, value := range j.Data {
		payload[key] = value
	}
	aps := map[string]any{
		"alert":           map[string]string{"title": title(j), "body": body(j)},
		"mutable-content": 1,
	}
	if !isChatReason(j.Data["reason"]) {
		aps["sound"] = "default"
	}
	payload["aps"] = aps
	payload["openCampus"] = true
	response, err := sendJSON(ctx, client, p.origin+"/3/device/"+url.PathEscape(j.Token), token, payload, map[string]string{
		"apns-topic": p.appID, "apns-push-type": "alert",
		"apns-expiration":  strconv.FormatInt(now.Add(time.Hour).Unix(), 10),
		"apns-collapse-id": strconv.FormatInt(j.ID, 10),
	})
	if err != nil {
		return delivery{Result: "retry"}
	}
	defer response.Body.Close()
	if response.StatusCode == http.StatusOK {
		return delivery{Result: "sent"}
	}
	var failure struct{ Reason string }
	_ = json.NewDecoder(io.LimitReader(response.Body, 16384)).Decode(&failure)
	if response.StatusCode == http.StatusGone && failure.Reason == "Unregistered" {
		return delivery{Result: "invalid_token"}
	}
	if failure.Reason == "ExpiredProviderToken" {
		p.refreshAt = time.Time{}
	}
	return retryDelivery(response)
}

func (*fcm) platform() string { return "android" }

func (p *fcm) authorization(ctx context.Context, client *http.Client, now time.Time) (string, error) {
	if now.Before(p.refreshAt) {
		return p.token, nil
	}
	assertion, err := signJWT(map[string]string{"alg": "RS256", "typ": "JWT", "kid": p.keyID}, map[string]any{
		"iss": p.email, "aud": fcmOAuthURL, "scope": "https://www.googleapis.com/auth/firebase.messaging",
		"iat": now.Unix(), "exp": now.Add(time.Hour).Unix(),
	}, func(hash []byte) ([]byte, error) {
		return rsa.SignPKCS1v15(rand.Reader, p.key, crypto.SHA256, hash)
	})
	if err != nil {
		return "", err
	}
	form := url.Values{
		"grant_type": {"urn:ietf:params:oauth:grant-type:jwt-bearer"}, "assertion": {assertion},
	}
	request, err := http.NewRequestWithContext(ctx, http.MethodPost, fcmOAuthURL, strings.NewReader(form.Encode()))
	if err != nil {
		return "", err
	}
	request.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	response, err := client.Do(request)
	if err != nil {
		return "", err
	}
	defer response.Body.Close()
	var output struct {
		Token     string `json:"access_token"`
		ExpiresIn int64  `json:"expires_in"`
	}
	if response.StatusCode != http.StatusOK ||
		json.NewDecoder(io.LimitReader(response.Body, 16384)).Decode(&output) != nil || output.Token == "" {
		return "", errors.New("could not authorize Firebase delivery")
	}
	p.token = output.Token
	p.refreshAt = now.Add(time.Duration(max(0, min(output.ExpiresIn, 3600)-60)) * time.Second)
	return p.token, nil
}

func (p *fcm) send(ctx context.Context, client *http.Client, j job) delivery {
	token, err := p.authorization(ctx, client, time.Now())
	if err != nil {
		return delivery{Result: "retry"}
	}
	// A data message lets the installed app use its own notification channels
	// and honor the device's chat sound setting while it is backgrounded.
	navigation, err := json.Marshal(j.Data)
	if err != nil {
		return delivery{Result: "retry"}
	}
	data := map[string]string{
		"title": title(j), "message": body(j), "body": string(navigation),
		"reason": j.Data["reason"], "openCampus": "true",
	}
	response, err := sendJSON(ctx, client, "https://fcm.googleapis.com/v1/projects/"+p.project+"/messages:send", token,
		map[string]any{"message": map[string]any{
			"token": j.Token,
			"data":  data,
			"android": map[string]any{
				"ttl": "3600s", "priority": "high", "restricted_package_name": p.appID,
			},
		}}, nil)
	if err != nil {
		return delivery{Result: "retry"}
	}
	defer response.Body.Close()
	if response.StatusCode == http.StatusOK {
		_, _ = io.Copy(io.Discard, io.LimitReader(response.Body, 16384))
		return delivery{Result: "sent"}
	}
	if response.StatusCode == http.StatusUnauthorized {
		p.refreshAt = time.Time{}
	}
	var result struct {
		Error struct {
			Details []struct {
				ErrorCode string `json:"errorCode"`
			}
		}
	}
	_ = json.NewDecoder(io.LimitReader(response.Body, 16384)).Decode(&result)
	for _, detail := range result.Error.Details {
		if detail.ErrorCode == "UNREGISTERED" {
			return delivery{Result: "invalid_token"}
		}
	}
	return retryDelivery(response)
}

func isChatReason(reason string) bool {
	return strings.HasPrefix(reason, "chat-")
}

func title(j job) string {
	if value := strings.TrimSpace(j.Data["title"]); value != "" {
		return value
	}
	return "Open Campus"
}

func body(j job) string {
	if value := strings.TrimSpace(j.Data["body"]); value != "" {
		return value
	}
	if isChatReason(j.Data["reason"]) {
		return "你有一条新消息"
	}
	return "你有一条新通知"
}

func sendJSON(ctx context.Context, client *http.Client, endpoint, bearer string, input any, headers map[string]string) (*http.Response, error) {
	payload, err := json.Marshal(input)
	if err != nil {
		return nil, err
	}
	request, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint, bytes.NewReader(payload))
	if err != nil {
		return nil, err
	}
	request.Header.Set("Content-Type", "application/json")
	request.Header.Set("Authorization", "Bearer "+bearer)
	for name, value := range headers {
		request.Header.Set(name, value)
	}
	return client.Do(request)
}

func retryDelivery(response *http.Response) delivery {
	value := response.Header.Get("Retry-After")
	delay, err := strconv.ParseInt(value, 10, 64)
	if err != nil {
		if timestamp, err := http.ParseTime(value); err == nil {
			delay = int64(time.Until(timestamp).Seconds())
		}
	}
	if response.StatusCode == http.StatusTooManyRequests {
		delay = max(delay, 60)
	}
	return delivery{Result: "retry", RetryAfter: max(0, delay)}
}
