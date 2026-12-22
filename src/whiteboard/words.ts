import { messages, type Message } from "../i18n/messages";

/** The words of a whiteboard window, in the language its page has now. It loads no native bridge, so the engine tests can use it. */
export const tr = (key: Message): string => messages[document.documentElement.lang?.startsWith("es") ? "es" : "en"][key];
