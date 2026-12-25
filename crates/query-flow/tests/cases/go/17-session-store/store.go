package main

import "fmt"

type Session struct {
	User   string
	Values map[string]string
}

type Store struct {
	next     int
	sessions map[string]*Session
}

func newStore() *Store {
	return &Store{sessions: map[string]*Session{}}
}

func (s *Store) Create(user string) string {
	s.next++
	id := fmt.Sprintf("sess-%d", s.next)
	s.sessions[id] = &Session{User: user, Values: map[string]string{}}
	return id
}

func (s *Store) Set(id, key, value string) {
	if sess, ok := s.sessions[id]; ok {
		sess.Values[key] = value
	}
}

func (s *Store) Value(id, key string) string {
	if sess, ok := s.sessions[id]; ok {
		return sess.Values[key]
	}
	return ""
}

func (s *Store) Snapshot(id string) Session {
	return *s.sessions[id]
}
