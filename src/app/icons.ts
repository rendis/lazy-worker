// The icons of the page, drawn from the names that the markup and the modules give (`data-lucide`).
import {
  Activity, BotMessageSquare, Quote, SquarePen, UsersRound, CornerUpLeft, Clock3, ListFilter, Table2, FileAudio, PanelRight, SquareCheckBig, Star, AlignLeft, AppWindow, AudioLines, BookOpen, ArrowDown, ArrowDownLeft, ArrowLeft, ArrowRight, ArrowUpRight, ArrowUpDown, ArrowUpNarrowWide, ArrowDownWideNarrow, ChevronLeft, Ellipsis, FolderInput, Funnel, MessageSquareText, NotebookPen, Scissors, Type, Bell, BellOff, Bookmark, Bot, Box, Brain, Gauge, CircleOff, OctagonPause, LayoutList, Building2, Calendar, CalendarClock, CalendarDays, Check, ChevronDown, ChevronRight, Circle, CircleAlert, CircleCheck, CircleDot, CircleHelp, CircleMinus,
  CirclePlay, CirclePlus, CircleStop, CircleX, Clock, Cloud, Code, Coffee, Columns2, Contrast, Copy, Cpu, Database, Download, ExternalLink, Eye, EyeOff, Fingerprint, FlaskConical, File as FileIcon, FileArchive, FileImage, FileText, Folder,
  FilePlus, FolderKey, FolderOpen, FolderPlus, FolderUp, Globe, Hand, HardDrive, Hash, History, Hourglass, House, IdCard, Image as ImageIcon, Inbox, ImageOff, Images, Infinity as InfinityIcon, Info, KeyRound, KeySquare, Split, Merge, Keyboard, Languages, Laptop, LaptopMinimal, Lightbulb,
  Layers, LayoutGrid, Link, List, ListChecks, ListPlus, ListX, LoaderCircle, Lock, LockKeyhole, LockKeyholeOpen, LogIn, LogOut, Mail, Maximize2, Megaphone, MessageSquare, Mic, Minimize2, Monitor, MonitorSmartphone, MonitorUp, Moon, MousePointer2, Network,
  PanelLeftClose, PanelLeftOpen, Paperclip, Pause, Pencil, PictureInPicture2, Pin, PinOff, Play, PlugZap, Plus, Power, Puzzle, Radio, Receipt, RefreshCw, Repeat, Rocket, RotateCcw, Route, ScrollText, Search, Send, Server, Settings, Share2, Shield, ShieldCheck, ShieldOff,
  SlidersHorizontal, Sparkles, Square, SquareArrowOutUpRight, SquareTerminal, Sun, Sunrise, Sunset, Tag, Terminal, Timer, Trash2, TriangleAlert, Upload, UserMinus, UserRound, Users, Volume2, WandSparkles, MessageCircle, X, Zap,
  Shapes, Tags, Undo2, ChevronsUpDown, ChevronsDownUp, GitMerge, Settings2, FolderCheck, CornerDownRight, UserRoundPlus, TextCursorInput, Accessibility, Wifi, WifiOff, SkipForward, PanelTop, ArrowLeftRight, Gift,
  PenTool, Clapperboard, FilePenLine,
  createIcons,
} from "lucide";

/** Draws every `data-lucide` icon that the page holds now. */
export function renderIcons(): void {
  createIcons({
    icons: {
      Activity, BotMessageSquare, Quote, SquarePen, UsersRound, CornerUpLeft, Clock3, ListFilter, Table2, FileAudio, PanelRight, SquareCheckBig, Star, AlignLeft, AppWindow, AudioLines, BookOpen, ArrowDown, ArrowDownLeft, ArrowLeft, ArrowRight, ArrowUpRight, ArrowUpDown, ArrowUpNarrowWide, ArrowDownWideNarrow, ChevronLeft, Ellipsis, FolderInput, Funnel, MessageSquareText, NotebookPen, Scissors, Type, Bell, BellOff, Bookmark, Bot, Box, Brain, Gauge, CircleOff, OctagonPause, LayoutList, Building2, Calendar, CalendarClock, CalendarDays, Check, ChevronDown, ChevronRight, Circle, CircleAlert, CircleCheck, CircleDot, CircleHelp,
      CircleMinus, CirclePlay, CirclePlus, CircleStop, CircleX, Clock, Cloud, Code, Coffee, Columns2, Contrast, Copy, Cpu, Database, Download, ExternalLink, Eye, EyeOff, Fingerprint, FlaskConical, File: FileIcon, FileArchive, FileImage, FileText,
      Folder, FilePlus, FolderKey, FolderOpen, FolderPlus, FolderUp, Globe, Hand, HardDrive, Hash, History, Hourglass, House, IdCard, Image: ImageIcon, Inbox, ImageOff, Images, Infinity: InfinityIcon, Info, KeyRound, KeySquare, Split, Merge, Keyboard, Languages, Laptop,
      LaptopMinimal, Lightbulb, Layers, LayoutGrid, Link, List, ListChecks, ListPlus, ListX, LoaderCircle, Lock, LockKeyhole, LockKeyholeOpen, LogIn, LogOut, Mail, Maximize2, Megaphone, MessageSquare, Mic, Minimize2, Monitor, MonitorSmartphone, MonitorUp, Moon,
      MousePointer2, Network, PanelLeftClose, PanelLeftOpen, Paperclip, Pause, Pencil, PictureInPicture2, Pin, PinOff, Play, PlugZap, Plus, Power, Puzzle, Radio, Receipt, RefreshCw, Repeat, Rocket, RotateCcw, Route, ScrollText, Search, Send, Server, Settings, Share2,
      Shield, ShieldCheck, ShieldOff, SlidersHorizontal, Sparkles, Square, SquareArrowOutUpRight, SquareTerminal, Sun, Sunrise, Sunset, Tag, Terminal, Timer, Trash2, TriangleAlert, Upload, UserMinus,
      UserRound, Users, Volume2, WandSparkles, MessageCircle, X, Zap,
      Shapes, Tags, Undo2, ChevronsUpDown, ChevronsDownUp, GitMerge, Settings2, FolderCheck, CornerDownRight, UserRoundPlus, TextCursorInput, Accessibility, Wifi, WifiOff, SkipForward, PanelTop, ArrowLeftRight, Gift,
      PenTool, Clapperboard, FilePenLine,
    },
    attrs: { "aria-hidden": "true", "stroke-width": 1.75 },
  });
  settleIcons();
}

/**
 * Lucide leaves `data-lucide` on the drawn SVG, so its next call would draw every icon of the page again: an icon that
 * the pointer pressed would leave the page before the release, and the click would be lost. A drawn icon drops the mark,
 * so only new marks are drawn; setting it again on a drawn icon asks for another glyph.
 */
export function settleIcons(root: ParentNode = document): void {
  for (const drawn of root.querySelectorAll("svg[data-lucide]")) drawn.removeAttribute("data-lucide");
}
