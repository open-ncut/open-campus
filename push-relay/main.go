package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/signal"
	"strings"
	"sync"
	"syscall"
	"time"
)

type job struct {
	ID    int64             `json:"id"`
	Lease string            `json:"lease"`
	Token string            `json:"token"`
	Data  map[string]string `json:"data"`
}

type delivery struct {
	Result     string `json:"result"`
	RetryAfter int64  `json:"retry_after,omitempty"`
}

type provider interface {
	platform() string
	send(context.Context, *http.Client, job) delivery
}

type relay struct {
	client  *http.Client
	backend string
	token   string
	appID   string
}

func main() {
	if err := run(); err != nil {
		log.Fatal(err)
	}
}

func newClient() *http.Client {
	transport := http.DefaultTransport.(*http.Transport).Clone()
	// Both the campus API and provider origins are fixed for this process.
	transport.Proxy = nil
	return &http.Client{
		Transport: transport,
		Timeout:   20 * time.Second,
		CheckRedirect: func(_ *http.Request, _ []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}
}

func run() error {
	backend := os.Getenv("OPEN_CAMPUS_PUSH_BACKEND")
	if backend == "" {
		backend = "http://127.0.0.1:3000"
	}
	if !loopbackBackend(backend) {
		return errors.New("OPEN_CAMPUS_PUSH_BACKEND must be a loopback HTTP origin")
	}
	token := os.Getenv("OPEN_CAMPUS_PUSH_WORKER_TOKEN")
	if !validWorkerToken(token) {
		return errors.New("OPEN_CAMPUS_PUSH_WORKER_TOKEN must have at least 32 printable ASCII bytes without spaces")
	}
	appID := os.Getenv("OPEN_CAMPUS_PUSH_APP_ID")
	if appID == "" {
		appID = "xyz.blueskyweb.app"
	}
	if !validIdentifier(appID) {
		return errors.New("invalid OPEN_CAMPUS_PUSH_APP_ID")
	}
	providers, err := loadProviders(appID)
	if err != nil {
		return err
	}
	if len(providers) == 0 {
		return errors.New("configure an APNs key or an FCM service account")
	}
	client := newClient()
	defer client.CloseIdleConnections()
	relay := relay{client: client, backend: strings.TrimSuffix(backend, "/"), token: token, appID: appID}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	var workers sync.WaitGroup
	for _, transport := range providers {
		workers.Add(1)
		go func() {
			defer workers.Done()
			relay.consume(ctx, transport)
		}()
	}
	workers.Wait()
	return nil
}

func loopbackBackend(raw string) bool {
	parsed, err := url.Parse(raw)
	if err != nil || parsed.Scheme != "http" || parsed.User != nil ||
		parsed.Opaque != "" || parsed.RawQuery != "" || parsed.ForceQuery || parsed.Fragment != "" ||
		(parsed.Path != "" && parsed.Path != "/") {
		return false
	}
	ip := net.ParseIP(parsed.Hostname())
	return ip != nil && ip.IsLoopback()
}

func validWorkerToken(token string) bool {
	if len(token) < 32 {
		return false
	}
	for i := 0; i < len(token); i++ {
		if b := token[i]; b < 0x21 || b > 0x7e {
			return false
		}
	}
	return true
}

func validIdentifier(value string) bool {
	return value != "" && len(value) <= 160 && strings.IndexFunc(value, func(r rune) bool {
		return !(r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9' || strings.ContainsRune("._-", r))
	}) == -1
}

func (r relay) consume(ctx context.Context, transport provider) {
	for ctx.Err() == nil {
		worked, err := r.deliverOne(ctx, transport)
		if err != nil && ctx.Err() == nil {
			log.Printf("%s push queue: %v", transport.platform(), err)
		}
		if worked && err == nil {
			continue
		}
		delay := 2 * time.Second
		if err != nil {
			delay = 10 * time.Second
		}
		timer := time.NewTimer(delay)
		select {
		case <-ctx.Done():
			timer.Stop()
		case <-timer.C:
		}
	}
}

func (r relay) deliverOne(ctx context.Context, transport provider) (bool, error) {
	var next *job
	if err := r.post(ctx, "/lease", map[string]string{"platform": transport.platform(), "app_id": r.appID}, &next); err != nil {
		return false, err
	}
	if next == nil {
		return false, nil
	}
	result := transport.send(ctx, r.client, *next)
	if result.Result == "retry" && ctx.Err() == nil {
		log.Printf("%s push delivery rescheduled", transport.platform())
	}
	// Release or acknowledge an owned lease even when shutting down, if possible.
	ack, cancel := context.WithTimeout(context.WithoutCancel(ctx), 5*time.Second)
	defer cancel()
	return true, r.post(ack, "/finish", struct {
		ID    int64  `json:"id"`
		Lease string `json:"lease"`
		delivery
	}{next.ID, next.Lease, result}, nil)
}

func (r relay) post(ctx context.Context, path string, input, output any) error {
	data, err := json.Marshal(input)
	if err != nil {
		return err
	}
	request, err := http.NewRequestWithContext(ctx, http.MethodPost, r.backend+"/internal/push"+path, bytes.NewReader(data))
	if err != nil {
		return errors.New("could not build campus request")
	}
	request.Header.Set("Content-Type", "application/json")
	request.Header.Set("Authorization", "Bearer "+r.token)
	response, err := r.client.Do(request)
	if err != nil {
		return errors.New("campus API request failed")
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK && response.StatusCode != http.StatusNoContent {
		return fmt.Errorf("campus API returned HTTP %d", response.StatusCode)
	}
	if output == nil {
		return nil
	}
	if err := json.NewDecoder(io.LimitReader(response.Body, 16384)).Decode(output); err != nil {
		return errors.New("campus API returned an invalid push lease")
	}
	return nil
}
