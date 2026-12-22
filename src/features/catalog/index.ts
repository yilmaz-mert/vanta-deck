/**
 * The game catalog's public entry for other features: Settings shows
 * `CatalogSourcesPanel`, Overview lists the newest entries with
 * `useCatalogCovers` and calls `startAtNewest` before it opens the page. The page itself (`CatalogPage`) is loaded lazily by
 * the shell.
 */
export { startAtNewest } from "./catalog-page";
export { CatalogSourcesPanel } from "./CatalogSettings";
export { useCatalogCovers } from "./useCatalogCovers";
