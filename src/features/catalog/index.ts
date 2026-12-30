/**
 * The game catalog's public entry for other features: Settings shows
 * `CatalogSourcesPanel`, Overview lists the newest entries with
 * `useCatalogCovers`, asks `firstRead` whether there can be any yet and calls
 * `startAtNewest` before it opens the page. The page itself (`CatalogPage`) is loaded lazily by
 * the shell.
 */
export { startAtNewest } from "./catalog-page";
export { firstRead } from "./catalog-view";
export { CatalogSourcesPanel } from "./CatalogSettings";
export { useCatalogCovers } from "./useCatalogCovers";
