CREATE TABLE repositories(
 repo TEXT PRIMARY KEY, stars INTEGER, forks INTEGER, head TEXT, agent_signals TEXT
);
CREATE TABLE bugs(
 id TEXT PRIMARY KEY, repo TEXT NOT NULL REFERENCES repositories, title TEXT NOT NULL,
 description TEXT NOT NULL, invariant TEXT NOT NULL, counterfactual TEXT NOT NULL,
 quality TEXT CHECK(quality IN ('reported','corroborated','demonstrated','reproduced','verified')),
 reproduction TEXT NOT NULL
);
CREATE TABLE tags(bug TEXT REFERENCES bugs,dimension TEXT,value TEXT,PRIMARY KEY(bug,dimension,value));
CREATE INDEX by_tag ON tags(dimension,value);
CREATE TABLE sources(url TEXT PRIMARY KEY,repo TEXT,kind TEXT,ref TEXT);
CREATE TABLE evidence(bug TEXT REFERENCES bugs,url TEXT REFERENCES sources,role TEXT,label TEXT,
 PRIMARY KEY(bug,url,role));
CREATE TABLE snippets(bug TEXT REFERENCES bugs,path TEXT,revision TEXT,code TEXT,
 PRIMARY KEY(bug,path,revision,code));
CREATE TABLE related(bug TEXT REFERENCES bugs,relation TEXT,other TEXT REFERENCES bugs,
 PRIMARY KEY(bug,relation,other),CHECK(bug<>other));
CREATE VIEW browser_cases AS
 SELECT b.*,
 (SELECT group_concat(dimension||':'||value,' ') FROM tags WHERE bug=b.id) tags,
 (SELECT json_group_array(json_object('role',role,'url',url,'label',label)) FROM
    (SELECT * FROM evidence WHERE bug=b.id ORDER BY rowid)) evidence,
 (SELECT json_group_array(json_object('path',path,'revision',revision,'code',code)) FROM
    (SELECT * FROM snippets WHERE bug=b.id ORDER BY rowid)) snippets
 FROM bugs b;
CREATE VIRTUAL TABLE search USING fts5(id UNINDEXED,repo,title,description,invariant,counterfactual,tags,reproduction,snippets,evidence);
