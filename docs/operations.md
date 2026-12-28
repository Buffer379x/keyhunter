# Installation und Betrieb

## Unraid im LAN

1. Lade das [Unraid-Template](https://raw.githubusercontent.com/Buffer379x/keyhunter/main/deploy/unraid/keyhunter.xml) und lege es im Ordner `/boot/config/plugins/dockerMan/templates-user` ab. Wähle in der Docker-Ansicht **Add Container** und das KeyHunter-Template.
2. Das Feld **Repository** enthält `ghcr.io/buffer379x/keyhunter:latest`. Unraid lädt das Image beim Anwenden aus dem [GitHub-Package](https://github.com/users/Buffer379x/packages/container/package/keyhunter).
3. Wähle ein eigenes lokales Appdata-Verzeichnis für `/data`. Das aktuelle Unraid-Template bereitet diesen Ordner beim Start vor. Nutze für SQLite ein lokales Dateisystem. Benachrichtigungen richtest du in der App ein (siehe [notifications.md](notifications.md)); eine ältere ntfy-Datei kannst du weiter als `/config` schreibgeschützt einbinden.
4. Öffne die WebUI in Unraid. Bei eigener LAN-IP erreichst du sie direkt unter `http://<Container-IP>:3000`. Im Bridge-Modus verwendest du die IP des Unraid-Hosts und den veröffentlichten Port.
5. Verwende den Code aus der Datei `bootstrap-token` im gemounteten Datenverzeichnis, um deinen Eigentümerzugang einzurichten. Im Unraid-Terminal zeigt ihn auch `docker exec KeyHunter /app/keyhunter --setup-code`.

### Rechte am Datenordner

Das Unraid-Template ab 0.2.3 richtet nach dem Start die Rechte am eingebundenen `/data` und den bekannten Datenbank- und Zugangsdateien ein (`--init-unraid-data`). Danach läuft der Webdienst als UID/GID `10001:10001` ohne Linux-Capabilities. Seit 1.1.1 erledigt das das Binary selbst; das Image enthält keine Shell mehr. Der Start bricht ab, wenn `/data` kein eigener Mount ist oder eine der Dateien ein Symlink bzw. ein Hardlink ist. Andere Dateien und der optionale `/config`-Mount behalten ihre Rechte. Für einen vorhandenen Unraid-Container muss das aktualisierte Template einmal angewendet werden. Ein reines Image-Update behält die bisherigen Startparameter. Verwende dabei dasselbe Datenvolume.

Bei Compose oder einem eigenen `docker run` läuft das Image standardmäßig direkt als Nicht-Root-Benutzer. Stelle für manuelle Bind-Mounts sicher, dass der konfigurierte Benutzer schreiben kann. Alternativ initialisiert Docker ein benanntes Volume mit dem passenden Eigentümer. Als root startet der Webdienst nur mit `--init-unraid-data`, sonst bricht er mit „refusing to run the web app as root“ ab.

### Befehle im Container

Das Image ist distroless: Es enthält nur das Binary, die Webassets, glibc und die CA-Zertifikate, keine Shell, kein `cat` und keine Paketverwaltung. `docker exec KeyHunter sh` funktioniert deshalb nicht. Dateien im Datenordner liest du auf dem Host (Unraid: `/mnt/user/appdata/keyhunter`). Das Binary kennt diese Befehle:

| Befehl | Zweck |
|---|---|
| `/app/keyhunter --setup-code` | gibt den Einrichtungscode aus `bootstrap-token` aus |
| `/app/keyhunter --reset-owner` | setzt den Eigentümerzugang zurück (unten) |
| `/app/keyhunter --health` | Healthcheck des Containers, Exit-Code 0 nur bei Bereitschaft |

### Webadresse und HTTPS

`KEYHUNTER_ORIGIN` ist optional. Leer oder weggelassen funktioniert HTTP auf privaten IPv4- und IPv6-Adressen, auf Loopback und auf lokalen Hostnamen (ohne Punkt wie `tower` oder mit `.local`, `.lan`, `.home.arpa`, `.internal`). Verwende HTTP nur in einem vertrauenswürdigen LAN oder VPN. Passphrase, Sitzung und Zugangsdaten werden dabei ohne TLS übertragen.

Für HTTPS leite mit einem Reverse Proxy an Port 3000 weiter (Beispiele für Caddy, Nginx Proxy Manager und Traefik mit allen Variablen, HSTS und Fehlerbildern: [reverse-proxy.md](reverse-proxy.md)). Der Proxy muss den ursprünglichen Host einschließlich eines nicht standardmäßigen Ports weiterreichen. Falls der Proxy den Host umschreibt oder du genau eine Adresse erlauben möchtest, setze `KEYHUNTER_ORIGIN` auf die vollständige Browser-URL ohne Pfad. Wenn HTTP-Anmeldung und Änderungen gesperrt bleiben sollen, setze `KEYHUNTER_ALLOW_INSECURE_HTTP=false`.

### Anmeldeschutz und Passphrase

Nach fünf falschen Anmeldeversuchen innerhalb von 15 Minuten wartet die betroffene Adresse den Rest dieser 15 Minuten; andere Geräte melden sich weiter an. Über alle Adressen zusammen sind 100 Fehlversuche je 15 Minuten erlaubt, danach ist die Anmeldung für alle kurz gesperrt. Eine laufende Sitzung bleibt davon unberührt. Anfragen, deren Daten nicht innerhalb von 15 Sekunden vollständig ankommen, bricht der Server ab; keine Anfrage läuft länger als 60 Sekunden.

Hinter einem Reverse Proxy kommen alle Anfragen von der Adresse des Proxys und zählen damit als eine Quelle: Fünf Fehlversuche von irgendwoher sperren dann alle, die über den Proxy kommen. Setze deshalb `KEYHUNTER_TRUSTED_PROXY` auf die Adresse des Proxys, als IP oder Bereich (z. B. `172.18.0.0/16`, mehrere durch Komma getrennt). Nur für Anfragen von dort zählt die Adresse, die der Proxy in `X-Forwarded-For` einträgt; von rechts gelesen die erste, die nicht selbst zum Proxy gehört. Der Proxy muss den Header setzen bzw. ergänzen (nginx: `proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;`). Trage dort nie Adressen ein, von denen auch andere Geräte direkt zugreifen.

Unter **Einstellungen → System** änderst du die Passphrase: aktuelle Passphrase und zweimal die neue mit 12 bis 128 Zeichen. Die Sitzung in diesem Browser bleibt, alle anderen enden. **Überall abmelden** beendet alle Sitzungen, auch die aktuelle, etwa nach dem Verlust eines Geräts.

### Passphrase vergessen

Ohne Passphrase setzt du den Eigentümerzugang über die Kommandozeile zurück. Das geht nur mit Zugriff auf den Docker-Host bzw. das Datenvolume, nie über die Weboberfläche oder die API. `keyhunter --reset-owner` entfernt den Eigentümer und beendet alle Sitzungen, schreibt einen neuen Einrichtungscode in `bootstrap-token` im Datenverzeichnis (bzw. in die Datei aus `KEYHUNTER_BOOTSTRAP_FILE`) und vermerkt das im Log. Wunschliste, Bibliothek, Preise, Zuordnungen, Alarme und Einstellungen bleiben erhalten. Danach öffnest du KeyHunter und richtest den Zugang mit dem neuen Code und einer neuen Passphrase wieder ein; ein Neustart ist nicht nötig, der alte Code gilt nicht mehr. Den neuen Code zeigt `docker exec KeyHunter /app/keyhunter --setup-code` (Compose: `docker compose exec keyhunter /app/keyhunter --setup-code`).

Der Befehl muss als Eigentümer des Datenordners laufen, wie der Dienst selbst, sonst bricht er ohne Änderung ab:

- **Unraid** (der Container startet als root und wechselt dann zu UID 10001): im Unraid-Terminal `docker exec --user 10001:10001 KeyHunter /app/keyhunter --reset-owner`. Den Containernamen zeigt der Docker-Tab.
- **Compose**: `docker compose exec keyhunter /app/keyhunter --reset-owner`.
- **Gestoppter Container**, als einmaliger Lauf mit demselben Datenvolume: `docker run --rm --user 10001:10001 -v /mnt/user/appdata/keyhunter:/data ghcr.io/buffer379x/keyhunter:latest --reset-owner` (Pfad und Benutzer an deine Installation anpassen, bei Compose z. B. `--user 1000:1000`). Danach den Container wieder starten.

Bei einem Upgrade auf 0.2.2 kannst du für den direkten Zugriff per LAN-IP eine alte `KEYHUNTER_ORIGIN` entfernen oder leeren. Falls `KEYHUNTER_ALLOW_INSECURE_HTTP` auf `false` steht, setze es auf `true` oder entferne es. Das Datenvolume bleibt erhalten.

Bei einem bereits eingerichteten Container kannst du das Feld **Repository** direkt auf `ghcr.io/buffer379x/keyhunter:latest` ändern. Behalte das Datenvolume und die lokale Konfiguration. Unraids Funktion **Check for Updates** erkennt neue Images unter diesem Tag. Für eine feste Version lässt sich `latest` durch eine Versionsnummer ersetzen.

Wenn der Status **not available** ist, prüfe zuerst das Feld **Repository**. Eine lokal importierte Referenz wie `keyhunter:0.2.2` hat keine GHCR-Herkunft für die Updateprüfung. Mit der GHCR-Referenz kannst du **Check for Updates** erneut ausführen. Falls die Anzeige ausbleibt, teste im Unraid-Terminal `docker pull ghcr.io/buffer379x/keyhunter:latest`. Nach erfolgreichem Pull kannst du im Docker-Tab unter **Advanced View → Force Update** den Container aus seinem bestehenden Template neu erstellen. Bei diesem Schritt bleiben die eingebundenen Daten erhalten.

Die Veröffentlichung wurde unter Linux/amd64 mit Docker geprüft. Das XML ist für die manuelle Installation vorbereitet. Der Test auf einer Unraid-Installation macht der Eigentümer vor dem Release mit [release-1.0-acceptance.md](release-1.0-acceptance.md).

## Zugangsdaten

Melde dich als Eigentümer an und öffne **Einstellungen → Spieleindex → IGDB-Zugang**. Gib Client-ID und Client Secret deiner Twitch-Anwendung ein. KeyHunter prüft das Paar bei Twitch und übernimmt es direkt. Um den Zugang zu ersetzen, gib beide Werte erneut ein.

Beim Upgrade von 0.2.0 verwende das bestehende Datenvolume und hinterlege den IGDB-Zugang einmal in der App. Die alte Variable `KEYHUNTER_IGDB_ENV_FILE` und deren separater IGDB-Dateimount können aus der Containerkonfiguration entfernt werden. Gespeicherte Wünsche, Zuordnungen und Preisalarme bleiben im Datenvolume erhalten.

Der Server speichert die IGDB-Werte in `igdb-credentials.json` mit Rechten 0600 im Datenvolume. Die Einstellungen zeigen den Konfigurationsstatus. Die gespeicherten Werte sind für den Besitzer der Datei lesbar. Schütze das Datenvolume und alle Sicherungen entsprechend.

Benachrichtigungskanäle (ntfy, Telegram, Discord, E-Mail, Gotify, Pushover, Webhook) richtest du unter **Einstellungen → Benachrichtigungen** ein; Anleitung und Nachrichtenformat stehen in [notifications.md](notifications.md). Tokens, Passwörter und geheime Adressen speichert der Server in `notification-secrets.json` mit Rechten 0600 im Datenvolume und gibt sie nie zurück. Die bisherige ntfy-Datei bleibt gültig, bis in der App eine Topic-URL gespeichert wird: [ntfy.env.example](../deploy/ntfy.env.example) als Vorlage, bei Unraid im Konfigurationsmount unter `/config/ntfy.env`, bei Compose auf dem Host unter `work/local/runtime/config/ntfy.env`, Rechte 0600 und passender Eigentümer. `NTFY_URL` ist die vollständige Topic-URL; ein separater Bearer-Token erfordert HTTPS. Starte nach Änderung der ntfy-Datei neu.

## Konfiguration

Alle Einstellungen des Dienstes außer den Zugangsdaten laufen über Umgebungsvariablen oder die App. Ohne Angabe gilt der Standard.

| Variable | Standard | Wirkung |
|---|---|---|
| `KEYHUNTER_BIND` | `127.0.0.1:3000` (im Image `0.0.0.0:3000`) | Adresse und Port des Dienstes |
| `KEYHUNTER_DATA_DIR` | `data` (im Image `/data`) | Datenverzeichnis mit Datenbank, `bootstrap-token` und Zugangsdateien |
| `KEYHUNTER_FRONTEND_DIR` | `../frontend/dist` (im Image `/app/frontend`) | gebaute Weboberfläche |
| `KEYHUNTER_ORIGIN` | leer | genau eine erlaubte Browser-Adresse, siehe „Webadresse und HTTPS“ |
| `KEYHUNTER_ALLOW_INSECURE_HTTP` | `true` | HTTP-Anmeldung und Änderungen auf privaten Adressen; `false` verlangt HTTPS |
| `KEYHUNTER_TRUSTED_PROXY` | leer | IP oder Bereich des Reverse Proxys (kommagetrennt); nur von dort zählt `X-Forwarded-For` für die Anmeldedrossel |
| `KEYHUNTER_BOOTSTRAP_FILE` | `<Datenverzeichnis>/bootstrap-token` | Ablage des Einrichtungscodes |
| `KEYHUNTER_SHOP_DAILY_JOBS` | 500 | Standard-Tagesbudget je Shop, ganze Zahl von 1 bis 2000; ungültige Werte gelten als nicht gesetzt |
| `KEYHUNTER_NTFY_ENV_FILE` | leer | Pfad der älteren ntfy-Datei (`/config/ntfy.env`), siehe Zugangsdaten |

Compose liest `KEYHUNTER_UID`, `KEYHUNTER_GID`, `KEYHUNTER_PORT` und `KEYHUNTER_IMAGE` aus `.env` (Vorlage: [.env.example](../.env.example)). Das Unraid-Template setzt die übrigen Variablen unter „Advanced“.

## Grenzen und Zeiten

| Was | Wert |
|---|---|
| Wunschliste | keine Obergrenze (seit 0.9.0) |
| Tagesbudget je Shop | 20 bis 2000 Jobs pro UTC-Tag in der App, Standard 500 |
| Abstand zwischen zwei Abrufen eines Shops | Rest des UTC-Tages geteilt durch das verbleibende Budget, 20 s bis 1 h |
| Produktintervall je Shop | 15 Minuten bis 7 Tage, Standard 8 Stunden |
| Manuelle Prüfung | 15 Minuten Abstand zum letzten Abruf |
| Wiederholung nach vorübergehenden Fehlern | nach 2, 10 und 60 Minuten, danach im Intervall |
| Frische eines Preises | max(24 Stunden, 2 × effektives Intervall) |
| Nicht erreichbare Produktseite | nach 5 Fehlschlägen in Folge nur noch mit 4-fachem Intervall |
| Abrufhistorie / Log | 7 Tage / 7 Tage |
| Anfragen | Body höchstens 16 KiB, Daten innerhalb von 15 s, Antwort innerhalb von 60 s |
| Wunschlisten-Import | höchstens 100 Einträge und 128 KiB je Anfrage, die 128 KiB nur mit Sitzungscookie (sonst 16 KiB); die Seite teilt längere Dateien (bis 1000 Einträge, 2 MB) auf |
| Anmeldeversuche | 5 Fehlversuche je Adresse und 100 insgesamt in 15 Minuten |
| Sitzung | 30 Tage ab Anmeldung |

Das Prüftempo (häufig, normal, selten) einer Preisbeobachtung und die Frischeregel sind in [data-sources.md](data-sources.md) beschrieben.

## API

Die Weboberfläche nutzt `/api/v1/*` mit Sitzungscookie und CSRF-Token. Jede Route außer Einrichtung und Anmeldung prüft zuerst die Sitzung und liest danach erst Pfad, Query und Body: Ohne Sitzung antwortet sie immer mit 401, auch bei ungültigem Body. Fehler haben immer die Form `{"error": "<deutsche Meldung>", "code": "<fester Code>"}`. Codes: `invalid_request` (400), `unauthenticated` (401), `forbidden` (403), `not_found` (404), `timeout` (408), `conflict` (409), `method_not_allowed` (405), `too_large` (413), `unsupported_media_type` (415), `unprocessable` (422), `rate_limited` (429, mit `Retry-After`), `unavailable` (502/503/504) und `internal`. `GET /api/v1/counts` liefert die Zahlen der Navigation: `{"wishlist", "cart", "library", "alerts", "reviews"}` (aktive Alarme; `reviews` seit 1.6.1 die offenen Zuordnungen). `GET /api/v1/reviews` (1.6.1) listet diese Zuordnungen aller Wünsche für die Seite „Prüfen“, `waiting` zählt die ohne Produktdaten. `GET /api/v1/status/fetch` beschreibt den Abrufstatus, siehe „Jobs und Speicher“.

Bei Änderungen (alles außer `GET` und `HEAD`) prüft dieselbe Schicht nach der Sitzung auch `Origin` und CSRF-Token, bevor der Body ausgewertet wird: Eine fremde Seite bekommt 403, ohne dass ihr Inhalt ausgewertet wird. Den Body selbst liest der Server vorher vollständig ein (Grenzen siehe „Grenzen und Zeiten“).

`POST /api/v1/wishlist/import` nimmt die Datei des Wunschlisten-Exports: `{"version": 1, "items": [...], "dry_run": false}`. `version` muss `1` sein (sonst 422), `items` hat höchstens 100 Einträge (sonst 422), jeder Eintrag mit `platform` (der Name wie im Export, z. B. `Xbox One`) und `igdb_id` oder `title` (mit beiden zählt die IGDB-ID, ohne sie der Titel als manueller Titel). Seit 1.3.0 sind `tags` (Namen) und `priority` (`normal`, `low`, `lowest`) optional: Ein neuer Wunsch bekommt beides, ein Wunsch, der schon auf der Liste steht, bekommt die Tags zusätzlich und behält seine Priorität; ein ungültiger Tag wird ausgelassen. Weitere Felder des Exports werden ignoriert. Mit `"dry_run": true` meldet der Server nur, was passieren würde, und ändert nichts. Die Antwort enthält `dry_run`, `counts` und je Eintrag in Dateireihenfolge `results` mit `title`, `platform`, `status` und bei Bedarf `message`. Die Zustände: `added` (neu auf der Wunschliste), `existing` (schon auf der Liste oder in der Datei mehrfach), `library` (in der Bibliothek, bleibt dort), `unknown` (Plattform nicht unterstützt oder dem Katalog für dieses System unbekannt) und `invalid` (nicht im Format des Exports oder ohne gültigen Titel). Ein nicht erreichbarer Katalog beendet die Anfrage mit einem Fehler; ein erneuter Import ergänzt den Rest. Wiederholungen erkennt der Server innerhalb einer Anfrage; die Seite erkennt sie vor dem Aufteilen über die ganze Datei. Die erste Suche importierter Spiele läuft im normalen Abruftempo (siehe „Jobs und Speicher“).

Eigene Tags (seit 1.3.0): `GET /api/v1/tags` listet alle Tags mit `id`, `name`, `color` und `count` (Spiele der Wunschliste mit dem Tag). `POST /api/v1/tags` legt einen an (`name`, optional `color` aus `blue`, `teal`, `green`, `yellow`, `orange`, `pink`, `purple`, `grey`; ohne Farbe die am wenigsten benutzte), `PUT /api/v1/tags/{id}` benennt um oder färbt um, `DELETE /api/v1/tags/{id}` löscht den Tag samt seinen Zuordnungen. `PATCH /api/v1/wishlist/{id}/tags` ändert die Tags eines Spiels mit `add` (Namen; unbekannte werden neue Tags), `add_ids` (seit 1.3.1: vorhandene Tags per ID; eine nicht mehr vorhandene ID wird ignoriert) und `remove` (IDs) und antwortet mit dem Eintrag. Namen haben 1 bis 30 Zeichen und gelten ohne Rücksicht auf Groß- und Kleinschreibung als gleich, ein Spiel hat höchstens 10 Tags, insgesamt gibt es höchstens 100 (sonst 400 bzw. 409). Die ID eines gelöschten Tags wird nie wieder vergeben.

## Jobs und Speicher

Bekannte Produktseiten werden standardmäßig alle acht Stunden eingeplant; pro Shop ist das Intervall einstellbar. Die Discovery läuft frühestens täglich (bei längeren Produktintervallen entsprechend später) mit begrenzter Abdeckung. Jeder Shop hat ein Tagesbudget von standardmäßig 500 Jobs pro UTC-Tag. Unter **Einstellungen → Key-Shops** lässt es sich je Shop zwischen 20 und 2000 festlegen; ohne eigenen Wert gilt `KEYHUNTER_SHOP_DAILY_JOBS` (1–2000) und sonst 500. Eine Änderung wirkt ohne Neustart. Die Abrufe werden gleichmäßig über den Tag verteilt: Nach einem Abruf wartet der Shop den Rest des UTC-Tages geteilt durch das verbleibende Budget, mindestens 20 Sekunden und höchstens eine Stunde; der nächste erlaubte Zeitpunkt übersteht einen Neustart. Direkte Aktionen warten nicht auf diesen Tagesplan, zählen aber zum Budget; folgen mehr als drei aufeinander, halten die weiteren 10 Sekunden Abstand (seit 1.7.0, nicht beim Xbox Store): angeforderte Aktualisierungen, die erste Suche eines von Hand hinzugefügten Wunsches mit ihren Folgeseiten und der erste Preisabruf der dabei gefundenen oder von Hand hinzugefügten Produkte. Ein Import ist keine direkte Aktion: Die ersten Suchen importierter Wünsche und die Preise der dabei gefundenen Produkte warten wie Wiederholungssuchen auf ihren Platz im Tagesplan, damit eine Wiederherstellung von Hunderten Wünschen nicht das Budget eines Tages auf einmal verbraucht; **Jetzt prüfen** sucht ein einzelnes Spiel trotzdem sofort. Das Budget geht zuerst an angeforderte Aktualisierungen und erste Suchen von Hand hinzugefügter Wünsche, dann an lieferbare Preise aktiver Wünsche in allen Regionen (ob eine Region im Zielland gilt, spielt für den Abrufplan keine Rolle); jeder vierte Abruf eines Tages geht an die übrigen Jobs, und zwar reihum an Wiederholungssuchen, ausverkaufte Angebote, Editionsvorschauen und Discovery: Die Gruppe, die an der Reihe ist, bekommt ihren am längsten wartenden Job, hat sie keinen fälligen, der am längsten wartende der anderen drei. So kommt jede dieser Gruppen bei Engpass mindestens bei jedem sechzehnten Abruf dran, und Discovery und Wiederholungssuchen warten nicht mehr wochenlang hinter vielen Editionsvorschauen (seit 1.1). Vorübergehende Fehler werden nach 2, 10 und 60 Minuten wiederholt, danach im normalen Intervall. Ist eine Produktseite fünfmal in Folge nicht gefunden oder nicht lesbar, wird sie bis zum nächsten erfolgreichen Abruf nur noch mit vierfachem Intervall geprüft; das Log meldet das einmal (seit 0.9.3). Manuelle Prüfungen halten 15 Minuten Abstand zum letzten Abruf und schließen zuvor fehlgeschlagene Links ein. Pausiert ein Shop nach einem Fehler oder ist sein Tagesbudget verbraucht, behält eine manuelle Prüfung ihren Platz ganz vorne, bis er wieder Abfragen startet (seit 1.6.3).

`GET /api/v1/status/fetch` (angemeldet) zeigt je Shop das Budget (verbraucht, Limit und dessen Herkunft, aktueller Abstand, nächster möglicher Abruf, Abrufe je UTC-Stunde des Tages und den geschätzten Tagesbedarf), fällige Jobs, Pausen und die letzten 25 Abrufe. Der Tagesbedarf zählt die regelmäßigen Abrufe des aktuellen Plans: Produkte im angepassten Intervall, wöchentliche Suchen, beobachtete Vorschauen und die Discovery. Liegt er über dem Budget, werden Preise seltener aktualisiert als eingestellt. Die Historie wird 7 Tage aufbewahrt. `/health/ready` meldet 503, wenn ein Abrufdienst länger als fünf Minuten nicht reagiert. Der Container-Healthcheck ruft dafür `keyhunter --health` auf (das Image enthält kein curl mehr); er endet mit Exit-Code 0 nur bei einer Antwort 200. Compose und Unraid begrenzen den App-Speicher auf 512 MiB.

Seit 0.8.3 nennt `GET /api/v1/status/fetch` unter `upcoming` außerdem die fünf Abfragen, die als Nächstes laufen, mit geschätzter Startzeit. Seit 1.6.3 nennt `GET /api/v1/wishlist/{id}/checks` alle Abfragen eines Spiels mit ihrer geschätzten Startzeit (`at`), höchstens drei Tage im Voraus durchgerechnet; `hold` sagt, warum eine Abfrage gar nicht läuft (`shop` ausgeschaltet, `wish` pausiert, `all` alles pausiert, `rest` ruhende Edition), `waits`, warum ihr Shop gerade nichts startet (`retry` Pause nach einem Fehler, `budget` Tagesbudget verbraucht). Seit 1.7.0 startet `POST /api/v1/wishlist/{id}/parts` (Body `{}` oder `{"url": "<Xbox-Store-Link>"}`) die Prüfung **Einzelkauf** einer Edition und antwortet mit 202; `GET` auf derselben Adresse liefert `status` (`none`, `reading`, `ready`, `single`, `unclear`, `not_found`, `unavailable`), die Bestandteile mit ihren Preisen und unter `pending` die offenen Shop-Abfragen. `PUT /api/v1/wishlist/{id}/parts/skipped` (`{"ids": [...]}`) speichert, was nicht gebraucht wird. Die Shop-Abfragen der Bestandteile laufen wie **Jetzt prüfen** ganz vorne, zählen zum Tagesbudget und ruhen danach bis zur nächsten Prüfung. Seit 1.6.1 meldet `unreadable` je Shop, wenn er antwortet, aber seit dem letzten lesbaren Preis mindestens drei Produkte mit Preisverlauf keinen Preis mehr liefern (`affected`, `products`, `since`), sonst `null`. `GET /api/v1/status/fetch/runs` liefert die aufgezeichneten Abrufe (7 Tage) seitenweise mit Spiel und Region; `tone` (ok, warn, error), `q` (Volltext), `page` und `per_page` (10–200) filtern und blättern.

### Log

**Einstellungen → Log** (API `GET /api/v1/log` mit `level`, `q`, `page`, `per_page`) protokolliert Anmeldungen, Änderungen an Wunschliste, Bibliothek, Warenkorb, Zuordnungen, Preisalarmen und Einstellungen, zugestellte und fehlgeschlagene Benachrichtigungen sowie Fehler beim Abruf (ohne „Nicht gefunden“). Jeder Eintrag hat eine Stufe (Info, Warnung, Fehler) und einen Bereich. Einträge bleiben 7 Tage; jeder neue Eintrag löscht ältere automatisch. Passphrase, Sitzungen, Tokens, Zugangsdaten und Adressen der Benachrichtigungskanäle werden nie geschrieben. Wiederholte Hintergrundfehler erscheinen höchstens einmal pro Stunde.

## Beta auf Unraid

Ändere im bestehenden Container nur **Repository** von `ghcr.io/buffer379x/keyhunter:latest` auf `ghcr.io/buffer379x/keyhunter:beta` und wende die Änderung an. Die Beta erzeugt beim ersten Start unter `/data/.beta` eine eigene Momentaufnahme der Datenbank. Die Anmeldung und der Spieleindex-Zugang bleiben für den Test verfügbar. Die Beta startet mit ausgeschalteten Benachrichtigungskanälen und verwendet keine alte ntfy-Datei aus dem stabilen Container.

Beim Wechsel zurück zu `latest` öffnet der Container wieder die ursprüngliche Datenbank. Änderungen aus der Beta, etwa dort angelegte eigene Shops, bleiben im Beta-Verzeichnis und werden in die stabile Version nicht übernommen. Ein weiterer Start von `beta` verwendet dieselbe Beta-Kopie. Bewahre das bisherige Datenvolume in der Unraid-Konfiguration bei. Wer die Beta nicht mehr braucht, löscht den Ordner `.beta` im Datenverzeichnis; der nächste Start von `beta` legt eine frische Kopie an.

Jeder Push auf den Branch `beta` veröffentlicht nur das Beta-Image (`beta` und `beta-<Commit>`). Stabile Versionen erscheinen wie bisher über ein Release; das stabile Image sichert beim ersten Start die ursprüngliche Datenbank und migriert sie.

## Backup und Update

Es gibt drei Wege, geordnet nach Umfang:

1. **Wunschliste** (Export und Import): **Einstellungen → System → Sichern & Wiederherstellen**. Der Export schreibt Titel, Plattform, IGDB-ID und seit 1.3.0 die eigenen Tags und die Priorität als JSON-Datei. Der Import liest diese Datei, zeigt vorher, wie viele Spiele hinzukommen, schon auf der Liste oder in der Bibliothek sind oder dem Katalog unbekannt sind, und fügt erst nach deiner Bestätigung hinzu. Er geht pro Eintrag denselben Weg wie das Hinzufügen von Hand, löscht und überschreibt nichts, lässt Zuordnungen unberührt und ändert bei einem zweiten Import derselben Datei nichts. Preise, Zuordnungen, Alarme und Einstellungen sind nicht in der Datei. Der Import braucht für unbekannte Spiele den IGDB-Zugang. Die Shops durchsucht KeyHunter danach im normalen Abruftempo, nicht alle importierten Spiele auf einmal.
2. **Automatische Sicherung vor Migrationen** (siehe unten): eine Kopie der Datenbank vor einem Update, das das Schema ändert.
3. **Kaltbackup** des ganzen Datenverzeichnisses: der vollständige Stand (Datenbank mit Preisen, Zuordnungen, Alarmen, Einstellungen, Zugangsdaten).

### Kaltbackup und Wiederherstellung

Ein Kaltbackup ist eine Kopie des Datenverzeichnisses bei gestopptem Container, also ohne halb geschriebene Datenbankdateien. Das Datenbackup enthält den IGDB-Zugang (`igdb-credentials.json`), die Zugangsdaten der Benachrichtigungskanäle (`notification-secrets.json`) und die Anmeldedaten (`keyhunter.db`). Bewahre es auf einem getrennten Datenträger auf und schütze es wie ein Passwort. Eine getrennte ntfy-Datei (`/config/ntfy.env`) sicherst du ebenfalls.

**Sichern** (Unraid, Datenordner zum Beispiel `/mnt/user/appdata/keyhunter`):

1. Docker-Tab: Container **KeyHunter** stoppen (Compose: `docker compose stop keyhunter`).
2. Das ganze Verzeichnis kopieren, mit Rechten und allen Dateien einschließlich `keyhunter.db-wal` und `keyhunter.db-shm`, falls vorhanden: `cp -a /mnt/user/appdata/keyhunter /mnt/user/backups/keyhunter-$(date +%F)`.
3. Container wieder starten.

**Wiederherstellen** (auf demselben oder einem neuen Rechner):

1. Container stoppen, falls er läuft.
2. Das Datenverzeichnis leeren oder wegsichern und die Kopie an dessen Stelle legen: `cp -a /mnt/user/backups/keyhunter-2026-11-23/. /mnt/user/appdata/keyhunter/`.
3. Container mit **demselben Datenvolume** und mindestens der Version starten, mit der das Backup entstand. Auf Unraid richtet das Template die Rechte beim Start ein; bei Compose oder `docker run` muss der konfigurierte Benutzer (UID 10001 im Image) schreiben dürfen.
4. Prüfen: `/health/ready` antwortet, die Anmeldung mit der **Passphrase von damals** funktioniert (kein neuer Einrichtungscode), Wunschliste, Preise und Einstellungen sind da.

Dieser Ablauf ist praktisch nachgewiesen: `sh deploy/backup-restore-check.sh` baut mit der echten App (Prüfserver mit synthetischem Katalog, ohne Netz) ein Datenverzeichnis mit Einrichtung, Wünschen, Preisen und Einstellungen, kopiert es bei gestopptem Server und startet eine frische Instanz auf der Kopie. Wunschliste, Preis-Badges und Einstellungen müssen Byte für Byte übereinstimmen, die richtige Passphrase meldet an, eine falsche nicht.

Für ein **Update** gilt dasselbe in Kurzform: Container stoppen, Kaltbackup anlegen, neues Image ziehen, starten. Für einen **Rollback** nimmst du das vorherige Image zusammen mit dem Stand vor dem Update: entweder dein Kaltbackup oder die Kopie unter `backups` (siehe „Sicherung vor Migrationen“). Ein altes Image mit einer bereits migrierten Datenbank startet nicht zuverlässig.

### Parserprüfung vor dem Release

Die Shop-Leser hängen an der Seitenstruktur der Shops (siehe [data-sources.md](data-sources.md)). Bevor du ein Release veröffentlichst oder installierst, kannst du **von Hand** prüfen, ob sie noch Produkte mit Preisen finden. Das Skript ruft je Shop genau eine Produktseite ab (und die `robots.txt` des Shops), mit demselben Client, derselben Kennung `Keyhunter` und denselben Regeln wie die App. Es läuft nie automatisch, nicht in Tests, nicht in CI und nicht in `deploy/check.sh`.

```sh
KEYHUNTER_CANARY_CONSENT=1 sh deploy/parser-canary.sh \
  "https://www.eneba.com/de/xbox-<Produkt>-key-<Region>" \
  "https://driffle.com/de/<Produkt>-xbox-live-digital-<…>-p<Nummer>" \
  "https://www.xbox.com/games/store/-/<Produkt-ID>"
```

Ein Xbox-Store-Link (seit 1.5.0) wird nicht als Webseite gelesen, sondern über den Microsoft-Katalog (`displaycatalog.mp.microsoft.com`, Markt DE), ohne `robots.txt`.

Als Links nimmst du je einen Produktlink aus der App (Spieldetail → Angebote). `KEYHUNTER_IMAGE` wählt das Image (Voreinstellung: das Release-Image auf GHCR; lokal zum Beispiel `keyhunter:1.0.0`). Das Skript nennt zuerst, welche Adressen der Lauf kontaktiert (`https://<Shop>/robots.txt and <Link>`). Ohne `KEYHUNTER_CANARY_CONSENT=1` endet es danach mit `Refused: nothing was contacted. …` und Exit-Code 2, ohne Abruf. Mit Zustimmung nennt die App die Adressen vor dem ersten Abruf noch einmal. Die Ausgabe je Shop (englisch, wie die App sie schreibt): `ok: "<Produkt>", <n> offer(s), from <Cent> cents` heißt bestanden. Nicht bestanden sind `page read, "<Produkt>" but no price found: the parser may be broken`, `page read, "<Produkt>" is sold out; no price to compare, try another link` und `failed (<Fehlercode>): the page or the parser changed, or the shop refused`; dann endet das Skript mit Exit-Code 1. Es speichert nichts und öffnet die Datenbank nicht (der Container läuft ohne Datenvolume). Einen ausverkauften Treffer (`is sold out`) wertet es als nicht bestanden, weil kein Preis zu prüfen ist: nimm dann einen anderen Link.

## Offline-Installation

Die GitHub-Releases enthalten zugehörige Image-Archive mit Prüfsumme. Importiere das gewünschte Archiv mit `docker load -i DATEI.tar.gz` und verwende die darin enthaltene lokale Image-Referenz, zum Beispiel `keyhunter:0.2.3`. Für reguläre Updates über GitHub verwende die GHCR-Referenz im Template.


## GitHub-Veröffentlichung

Verwende als GitHub-Release-Titel die Versionsnummer, zum Beispiel `0.2.2`. Die Veröffentlichungs-Action veröffentlicht den numerischen Tag und `latest` als Image-Index für `linux/amd64`. Ein Release, das auf GitHub als **Pre-release** markiert ist (etwa `1.0.0-rc.1`), erscheint nur unter seinem eigenen Tag (`ghcr.io/buffer379x/keyhunter:1.0.0-rc.1`); `latest` bleibt beim letzten vollständigen Release. Die Version in `backend/Cargo.toml` muss dem Tag entsprechen. So kann auch Unraids Updateprüfung vor 7.4.0 den Image-Digest abrufen. Das Package benötigt die Sichtbarkeit **Public** für Abrufe ohne Anmeldung und unter **Manage Actions access** Schreibzugriff für das zugehörige Repository.


## Upgrade auf 0.3.0

Behalte das bestehende Datenvolume. Nach dem Update werden für gespeicherte Wünsche automatisch Suchjobs angelegt. Neue Produkte werden mit Titel, Edition und Plattform abgeglichen und eindeutige Katalogzuordnungen automatisch freigegeben. Die Wunschliste enthält weiterhin die bisherigen Spiele und Einstellungen. Falls ein gespeichertes Cover noch kein Hero-Bild hat, lädt eine erneute Katalogsuche die aktuellen IGDB-Metadaten.

## Upgrade auf 0.3.1

Behalte das Datenvolume und aktualisiere `ghcr.io/buffer379x/keyhunter:latest`. Die Migration stößt für bestehende Wünsche die Suche nach weiteren regionalen Varianten an. Die Abrufe erfolgen schrittweise innerhalb des eingestellten Tagesbudgets. Deine Länderpräferenz hebt passende Landesvarianten hervor; alle gefundenen Regionen bleiben sichtbar. Suche direkt im Eingabefeld der Kopfzeile, auch von Einstellungen und Preisalarmen aus. `Ctrl K` bzw. `Cmd K` fokussiert dieses Feld. Das Plus in der Wunschliste öffnet weiterhin den separaten Hinzufügen-Dialog.

## Upgrade auf 0.4.0

Datenvolume beibehalten und `ghcr.io/buffer379x/keyhunter:latest` aktualisieren. Die Migration ergänzt Dienstintervalle, die Quellenregistrierung, einen Cache für offizielle Editionsinhalte und getrennte Vorschau-Markierungen. Vorhandene Wünsche, Preise, Regeln und Zugangsdaten bleiben erhalten. Produktintervalle starten mit dem bisherigen Wert von 8 Stunden; sie lassen sich unter **Einstellungen → Key-Shops** ändern. IGDB befindet sich unter **Einstellungen → Spieleindex**.

Die Wunschliste lässt sich nach Hinzufügedatum, passendem Grundpreis und Alphabet sortieren; die Auswahl wird im Browser gespeichert. Unbekannte Preise stehen am Ende. Ein Klick auf eine andere Edition verändert keinen Wunschlisteneintrag. Die gespeicherte Edition bleibt gekennzeichnet und über „Zur gemerkten Edition“ erreichbar. Preisangebote werden über die Länderzeilen geöffnet; der Verlauf hat einen eigenen Schalter für Zielland bzw. alle Länder.

## Upgrade auf 0.4.1

Datenvolume beibehalten und `latest` aktualisieren. Die Migration ergänzt die Bibliothekszugehörigkeit und die Preisbasis für Wunschlisten-Badges. Bereits konfigurierte Intervalle werden erhalten, nicht auf acht Stunden zurückgesetzt. Unverändertes Speichern der Einstellungen ändert keine geplanten Abrufzeiten. Nach Shopfehlern wartet ein automatischer Wiederholungsversuch mindestens das konfigurierte Intervall und gegebenenfalls eine längere Shop-Pause.

Das Intervall gilt pro Produktseite, nicht als gleichzeitiger Komplett-Sync: erste Messungen, neu entdeckte Ländervarianten und Suchseiten können nacheinander erscheinen. Manuelles Aktualisieren bleibt mit 15 Minuten Abstand möglich. Die häufigeren Aktualisierungen der Oberfläche lesen ausschließlich lokale Daten. Bibliothekseinträge werden nicht weiter abgefragt; laufende Produktaufträge werden beim Kauf verworfen und offene Preisalarme abgebrochen. Beim Zurückverschieben bleiben Alarme deaktiviert, bis du sie bewusst wieder aktivierst. Bei mehr als 100 aktiven Wünschen ist zunächst Platz zu schaffen.

Erneutes bestätigtes Vormerken genau derselben vorhandenen Edition verschiebt sie zurück in die Wunschliste. Bei einer anderen Edition bleibt das ursprüngliche Spiel in der Bibliothek. Die Zuordnung verwendet die bei IGDB belegte Editionsfamilie; Fortsetzungen und Remaster werden nicht allein anhand ähnlicher Namen zusammengefasst.

## Upgrade auf 0.4.2

Datenvolume beibehalten und `latest` aktualisieren. Die additive Migration ergänzt Zuordnungen zwischen gemerkten Spielen und vorbereiteten Editionen sowie den Planungsstand der Editionssuche. Wünsche, Bibliothek, Preisbeobachtungen und Einstellungen bleiben bestehen. API-Zugangsdaten werden weiterhin ausschließlich im Datenvolume gespeichert.

Die Bibliothek zeigt das System unter dem Titel. Der Systemfilter enthält nur vorhandene Systeme; Filter und Sortierung bleiben im Browser erhalten. „Hinzugefügt am“ bezieht sich auf den gespeicherten Zeitpunkt der Übernahme in die Bibliothek, unabhängig vom früheren Wunschlistendatum.

## Sicherung vor Migrationen

Bevor ein Update das Datenbankschema ändert, legt KeyHunter automatisch eine Kopie unter `<Datenverzeichnis>/backups/keyhunter-schema-<Schema>-<Zeit>.db` an, zum Beispiel `keyhunter-schema-0025-1795000000000.db` (Schema 25 vor dem Update, vierstellig; die Zeit in Millisekunden); die drei neuesten bleiben erhalten. Ein Update ohne Migration (etwa 0.9.4 → 1.0) legt keine Kopie an. Rückweg: Container stoppen, die Kopie als `keyhunter.db` zurückkopieren (vorhandene `keyhunter.db-wal` und `-shm` vorher entfernen) und das vorherige Image starten.

## Upgrade auf 0.6.0

Datenvolume beibehalten. Migration 0011 ergänzt Abrufpriorität, Relevanz und eine Abrufhistorie. Beim Start werden Produktbestätigungen und Preisverlauf auf einen titelunabhängigen Fingerabdruck übertragen; umbenannte Shopprodukte bleiben dadurch bestätigt. Preisalarme beginnen ihre Auswertung einmalig neu, weil der Bereich eines Alarms nicht mehr von einzelnen Link-IDs abhängt: Liegt der Preis bereits unter einem Zielpreis, kann eine Benachrichtigung einmal erneut kommen (mit der üblichen Sperrzeit). Eneba-Aktivierungen stammen aus der strukturierten Länderliste; Angebote anderer Länder als Deutschland bleiben sichtbar, zählen aber weiterhin nicht als gültiger Bestpreis. Neue Installationen fragen das Zielland bei der Einrichtung ab. Migration 0012 überführt Wunschliste, Editionsvorschauen und Bibliothek in eine Zustandsspalte, 0013 merkt sich den Shop-Titel bestätigter Produkte. Editionsvorschauen, die 14 Tage nicht angesehen wurden, ruhen bis zum nächsten Öffnen.

## Upgrade auf 0.6.1

Datenvolume beibehalten; vor der Migration entsteht wie gewohnt eine Sicherung. Migration 0014 ergänzt ein Tagesbudget je Shop, den Zeitpunkt für die gleichmäßige Verteilung der Abrufe und eine Markierung für direkte Aktionen. Der Standard steigt von 120 auf 500 Jobs pro Shop und UTC-Tag; die Abrufe laufen nicht mehr am Stück bis zum Limit, sondern verteilt über den ganzen Tag.

**Unraid:** Die bisherige Vorlage schreibt `KEYHUNTER_SHOP_DAILY_JOBS=120` fest in den Container. Dieser Wert gilt nach dem Update weiter, bis du ihn änderst. Am einfachsten legst du das Budget in der App unter **Einstellungen → Key-Shops** fest: Der Wert dort hat Vorrang vor der Variablen und wirkt ohne Neustart. Alternativ setzt du die Variable im Container auf 500 oder leerst sie. Der Abrufstatus zeigt, woher das Limit stammt und wie viele Abrufe der aktuelle Plan pro Tag braucht.
