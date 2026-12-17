const builtInNames: Record<string, string> = { eneba: 'Eneba', driffle: 'Driffle', xbox: 'Xbox Store', igdb: 'IGDB' };

export const shopNames: Record<string, string> = Object.assign(Object.create(null), builtInNames);

export function shopNameMap(sources: { id: string; name?: string }[]) {
  return Object.assign(
    Object.create(null) as Record<string, string>,
    builtInNames,
    Object.fromEntries(sources.filter(source => source.name).map(source => [source.id, source.name])),
  );
}

export function setShopNames(sources: { id: string; name?: string }[]) {
  for (const id of Object.keys(shopNames)) {
    if (!Object.hasOwn(builtInNames, id)) delete shopNames[id];
  }
  Object.assign(shopNames, shopNameMap(sources));
}

export function shopTitle(id: string, name?: string | null, names = shopNames) {
  return name || (Object.hasOwn(names, id) ? names[id] : id);
}
