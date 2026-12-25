package main

import (
	"context"
	"strings"
)

type ctxKey int

const (
	requestIDKey ctxKey = iota
	userKey
)

type Handler func(ctx context.Context, path string) string

type Middleware func(Handler) Handler

func withRequestID(id string) Middleware {
	return func(next Handler) Handler {
		return func(ctx context.Context, path string) string {
			return next(context.WithValue(ctx, requestIDKey, id), path)
		}
	}
}

func withUser(name string) Middleware {
	return func(next Handler) Handler {
		return func(ctx context.Context, path string) string {
			return next(context.WithValue(ctx, userKey, name), path)
		}
	}
}

func chain(h Handler, mws ...Middleware) Handler {
	for i := len(mws) - 1; i >= 0; i-- {
		h = mws[i](h)
	}
	return h
}

func main() {
	var accessLog []string
	handler := func(ctx context.Context, path string) string {
		user, _ := ctx.Value(userKey).(string)
		reqID, _ := ctx.Value(requestIDKey).(string)
		accessLog = append(accessLog, reqID+" "+path)
		return "hello " + strings.ToUpper(user) + " from " + path
	}
	app := chain(handler, withRequestID("req-42"), withUser(source()))
	body := app(context.Background(), "/profile")

	sink("response-body", body)
	sink("access-log", accessLog)
	sink("settings-page", app(context.Background(), "/settings"))
}
