# Wijzigingen in Pally Bediening

## Versie 0.0.0.4 (11 december 2026), testversie

- Nieuw: een korte link maken naar een bestand of map in je Dropbox. Vraag bijvoorbeeld via WhatsApp: zoek het bestand verslag.pdf en stuur Marie een link. Pally Bediening zoekt het bestand, laat de Dropbox-app een link maken, maakt die korter met TinyURL en geeft hem aan Pally. Iedereen met de link kan het bestand openen.
- De privacyverklaring vertelt nu ook over TinyURL.
- Voor ontwikkelaars: commentaren in de code, README, CLAUDE.md en de bouwronde staan nu in het Engels. Het programma zelf blijft Nederlands en Engels (zoals je gewend bent).
- WhatsApp: nieuwe keuze "Veilig: kijken en openen" (geen typen of wissen op afstand).
- Korte Dropbox-link: het klembord wordt niet meer leeggemaakt; je oude tekst blijft bewaard voor schermlezers.
- Steviger: klembord-inhoud komt niet in het logboek; zoeken met te veel sterretjes hangt niet meer; een vastgelopen slot in de code wordt hersteld.
- Handleiding, wijzigingen en privacy staan nu als Markdown (`.md`). De README legt het project uit. In het programma hoor je nog gewoon gewone tekst (geen #-tekens).

## Versie 0.0.0.3 (11 december 2026), testversie

- Opdrachten via WhatsApp: blijft Pally midden in een opdracht stil, dan vraagt het programma Pally tot drie keer om verder te gaan.
- Lukt een opdracht niet helemaal, dan vertelt het programma Pally eerlijk welke stappen mislukt zijn, zodat Pally niet zegt dat het gelukt is.
- Het programma vindt nu ook vensters die bij een ander venster horen, zoals Opslaan als in Kladblok.
- Het programma vraagt Pally duidelijker om de uitkomst in WhatsApp te sturen.
- In het logboek staat nu wat Pally terugstuurt als het antwoord leeg is.

## Versie 0.0.0.2 (11 december 2026), testversie

- Pally gebruikt nu alleen het nieuwe adres (api.app.pally.com). Koppelen werkt weer.
- Opdrachten via WhatsApp en vragen op de computer werken weer: Pally neemt sinds kort hooguit 8000 tekens per bericht. Een langer bericht stuurt het programma nu in delen.

## Versie 0.0.0.1 (december 2026), testversie

- Helemaal nieuw gemaakt in Rust: sneller en zonder extra onderdelen.
- Met Pally praten op je computer, helemaal met het toetsenbord; antwoorden worden voorgelezen.
- Pally kan je computer bedienen: programma's, vensters, toetsen, typen, klikken, menu's, bestanden en mappen, externe schijven en clouddiensten (Dropbox, pCloud, OneDrive, Google Drive, iCloud, Box, MEGA).
- Word, Excel, PDF, tekst en RTF: maken, lezen, schrijven en opslaan.
- GoldWave: nieuw, opnemen, stoppen, openen, tot op de duizendste seconde selecteren, kopiëren, in een nieuw bestand plakken, opslaan onder een naam, en alle effecten via het menu.
- GoldWave mixen: mixen met Control M (op een tijd en met een volume), overgang (crossfade), plakken aan het begin of eind, stilte invoegen, fade in en fade out, volume, normaliseren, cue-punten en bestanden samenvoegen. Ook een hele map met liedjes en jingles na elkaar.
- GoldWave: mixen met Control M komt op de eindmarkering (de cursor), niet aan het begin van het bestand. Lukt dat niet, dan mixt het programma niets en zegt het waarom.
- GoldWave: een hele genummerde reeks (01, 02, 03 ...) in één keer inmixen, precies achter elkaar zonder gaten of overlap, beginnend op de cursor.
- GoldWave: na het mixen wordt het grote bestand altijd als WAV opgeslagen.
- Koppelen met Pally: een venster met de koppelcode, cijfers en letters apart uitgesproken, en een tweede keer Koppelen maakt de code niet meer ongeldig.
- Pally: het programma gebruikt nu het juiste adres van Pally (api.app.pally.com).
- Menu Help: Logboek bekijken en Logboek naar de maker sturen.
- Voordoen en nadoen (menu Voordoen, Control Alt K): het programma kijkt mee hoe jij iets doet en doet het daarna snel na. Foutjes haal je eruit met Control Alt Backspace, door "foutje" te zeggen, of achteraf in de lijst. Wachtwoorden worden nooit onthouden.
- Alles van Desktop Commander: processen, bestanden bewerken, zoeken in bestanden.
- Via WhatsApp: Pally herhaalt eerst wat Pally begrepen heeft; pas na jouw ja doet je computer het.
- Starten met Windows als beheerder.
- Werken op het inlogscherm en na een herstart (een Windows-service); zonder Windows-wachtwoord drukt het programma alleen op Enter.
- Kleuren (licht, donker, geel op zwart, zoals Windows), lettergrootte, Nederlands en Engels.
- Beveiliging: tekst op je computer is voor Pally nooit een opdracht; Pally kan geen beheerdersvragen van Windows beantwoorden (tenzij je dat zelf aanzet); duidelijke meldingen zonder foutcodes.
- Tekst op het scherm voorlezen (ook in plaatjes), USB-sticks en externe schijven bij naam.
- Ongedaan maken, geplande opdrachten en herinneringen, geluidjes, een computer wakker maken, bestanden delen via de cloud, iemand laten meekijken.
- Met de muis: ballonnetjes in het gesprek en een rechtsklikmenu.
- Zelf zoeken naar updates, met controle dat de update echt van de maker is.
- Alt+F4 vraagt: afsluiten (Ja), op de achtergrond (Nee) of niets doen (Annuleren).
- Koppelen met Pally zonder browser: het programma leest de koppelcode voor en zet hem op het klembord; je stuurt hem in WhatsApp naar Pally. Een verlopen code wordt vanzelf vervangen.
- De foutmelding bij het installeren ("Cannot focus a disabled or invisible window") is opgelost.
- MCP: Claude Desktop, Claude Code en andere AI-programma's kunnen de computer bedienen via Pally Bediening (met toestemming bij wijzigingen). Pally kan zelf andere MCP-servers gebruiken (mcp.json).
- Lijstje van wat er gebeurde na een klus met meer stappen.
- Noodknop Ctrl+Alt+Escape: stopt alles meteen, ook Claude en opdrachten via WhatsApp.
- Mislukt een opdracht via WhatsApp of een geplande opdracht, dan laat Pally je dat in WhatsApp weten, met de reden.
- Rondleiding bij de eerste start (ook in het menu Help).
- Installeren is eenvoudiger: alle keuzes (bureaublad, Startmenu, starten na het installeren) staan als vakjes op één scherm, de focus staat meteen op Installeren, en er is geen klaar-scherm meer.
- Soepeler: je kunt een vraag typen terwijl het programma naar WhatsApp kijkt, en de statusregel wordt niet meer steeds opnieuw voorgelezen.
- Het programma start altijd gemaximaliseerd, ook met Windows en als je het terughaalt met Ctrl+Alt+P.
