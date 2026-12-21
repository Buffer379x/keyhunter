// German names for the fixed vocabularies of IGDB (tab "Info", 1.6.0). A name missing here is shown as IGDB gives it.
const GENRES: Record<string, string> = {
  'Point-and-click': 'Point-and-Click',
  Fighting: 'Kampfspiel',
  Music: 'Musik',
  Platform: 'Jump ’n’ Run',
  Racing: 'Rennspiel',
  'Real Time Strategy (RTS)': 'Echtzeitstrategie',
  'Role-playing (RPG)': 'Rollenspiel',
  Simulator: 'Simulation',
  Strategy: 'Strategie',
  'Turn-based strategy (TBS)': 'Rundenstrategie',
  Tactical: 'Taktik',
  "Hack and slash/Beat 'em up": 'Hack and Slash',
  'Quiz/Trivia': 'Quiz',
  Pinball: 'Flipper',
  Adventure: 'Abenteuer',
  'Card & Board Game': 'Karten- und Brettspiel',
};
const THEMES: Record<string, string> = {
  'Science fiction': 'Science-Fiction',
  Survival: 'Überleben',
  Historical: 'Historisch',
  Stealth: 'Schleichen',
  Comedy: 'Komödie',
  Business: 'Wirtschaft',
  'Non-fiction': 'Sachthema',
  Educational: 'Lernspiel',
  Kids: 'Kinder',
  'Open world': 'Offene Welt',
  Warfare: 'Krieg',
  '4X (explore, expand, exploit, and exterminate)': '4X-Strategie',
  Mystery: 'Rätselhaft',
  Romance: 'Romantik',
};
const MODES: Record<string, string> = {
  'Single player': 'Einzelspieler',
  Multiplayer: 'Mehrspieler',
  'Co-operative': 'Koop',
  'Split screen': 'Geteilter Bildschirm',
  'Massively Multiplayer Online (MMO)': 'MMO',
};
const LINKS: Record<string, string> = {
  'Official Website': 'Offizielle Seite',
  'Community Wiki': 'Community-Wiki',
  Wikia: 'Fandom-Wiki',
};
const named = (names: Record<string, string>) => (name: string) => (Object.hasOwn(names, name) ? names[name] : name);
export const genreName = named(GENRES);
export const themeName = named(THEMES);
export const modeName = named(MODES);
export const linkName = named(LINKS);
