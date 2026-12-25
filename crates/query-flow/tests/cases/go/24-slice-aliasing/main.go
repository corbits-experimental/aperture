package main

type Playlist struct {
	Tracks []string
}

func (p Playlist) Clone() Playlist {
	return Playlist{Tracks: append([]string(nil), p.Tracks...)}
}

func replaceFirst(tracks []string, title string) {
	if len(tracks) > 0 {
		tracks[0] = title
	}
}

func addTrack(tracks []string, title string) {
	tracks = append(tracks, title)
}

func main() {
	base := Playlist{Tracks: []string{"Intro", "Interlude"}}
	snapshot := base.Clone()
	shared := base
	title := source()

	replaceFirst(base.Tracks, title)
	other := Playlist{Tracks: []string{"Outro"}}
	addTrack(other.Tracks, title)

	sink("shared", shared.Tracks)
	sink("snapshot", snapshot.Tracks)
	sink("other", other.Tracks)
	sink("second-track", base.Tracks[1])
}
