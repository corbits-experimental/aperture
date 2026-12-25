package main

import (
	"encoding/json"
	"log"
)

func main() {
	original := Profile{
		Name:     "Dana",
		Nickname: source(),
		Password: "",
		Tags:     []string{"admin"},
	}
	original.Password = original.Nickname

	data, err := json.Marshal(original)
	if err != nil {
		log.Fatal(err)
	}

	var decoded Profile
	if err := json.Unmarshal(data, &decoded); err != nil {
		log.Fatal(err)
	}

	sink("wire", string(data))
	sink("nickname", decoded.Nickname)
	sink("password", decoded.Password)
	sink("public-view", toPublic(decoded))
}
