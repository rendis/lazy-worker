import { system } from "../bridge/system";
import { articlesFor } from "./articles";

/** The articles of Help that this device can use (src/help/articles.ts has every one). */
export const articles = articlesFor(system);
