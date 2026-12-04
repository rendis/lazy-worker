// The icons of the page, drawn from the names that the markup and the modules give (`data-lucide`).
import {
  Activity, AlignLeft, AppWindow, AudioLines, ArrowLeft, ArrowRight, ArrowUpRight, ArrowUpDown, ChevronLeft, Ellipsis, FolderInput, Funnel, MessageSquareText, NotebookPen, Scissors, Type, Bell, BellOff, Bookmark, Bot, Box, Brain, Building2, Calendar, CalendarClock, CalendarDays, Check, ChevronDown, ChevronRight, Circle, CircleAlert, CircleCheck, CircleDot, CircleHelp, CircleMinus,
  CirclePlay, CirclePlus, CircleStop, CircleX, Clock, Cloud, Code, Coffee, Columns2, Contrast, Copy, Cpu, Database, Download, ExternalLink, Eye, EyeOff, Fingerprint, FlaskConical, File as FileIcon, FileArchive, FileImage, FileText, Folder,
  FolderKey, FolderOpen, FolderPlus, FolderUp, Globe, Hand, HardDrive, Hash, History, Hourglass, House, IdCard, Image as ImageIcon, Inbox, Infinity as InfinityIcon, Info, KeyRound, KeySquare, Languages, Laptop, LaptopMinimal,
  Layers, LayoutGrid, Link, List, ListChecks, ListPlus, ListX, LoaderCircle, Lock, LockKeyhole, LockKeyholeOpen, LogIn, LogOut, Mail, Maximize2, Megaphone, MessageSquare, Mic, Minimize2, Monitor, MonitorSmartphone, MonitorUp, Moon, MousePointer2, Network,
  PanelLeftClose, PanelLeftOpen, Paperclip, Pause, Pencil, PictureInPicture2, Pin, PinOff, Play, PlugZap, Plus, Power, Radio, Receipt, RefreshCw, Repeat, Rocket, RotateCcw, Route, ScrollText, Search, Send, Server, Settings, Share2, Shield, ShieldCheck, ShieldOff,
  SlidersHorizontal, Sparkles, Square, SquareArrowOutUpRight, SquareTerminal, Sun, Sunrise, Sunset, Tag, Terminal, Timer, Trash2, TriangleAlert, Upload, UserMinus, UserRound, Users, Volume2, X, Zap,
  createIcons,
} from "lucide";

/** Draws every `data-lucide` icon that the page holds now. */
export function renderIcons(): void {
  createIcons({
    icons: {
      Activity, AlignLeft, AppWindow, AudioLines, ArrowLeft, ArrowRight, ArrowUpRight, ArrowUpDown, ChevronLeft, Ellipsis, FolderInput, Funnel, MessageSquareText, NotebookPen, Scissors, Type, Bell, BellOff, Bookmark, Bot, Box, Brain, Building2, Calendar, CalendarClock, CalendarDays, Check, ChevronDown, ChevronRight, Circle, CircleAlert, CircleCheck, CircleDot, CircleHelp,
      CircleMinus, CirclePlay, CirclePlus, CircleStop, CircleX, Clock, Cloud, Code, Coffee, Columns2, Contrast, Copy, Cpu, Database, Download, ExternalLink, Eye, EyeOff, Fingerprint, FlaskConical, File: FileIcon, FileArchive, FileImage, FileText,
      Folder, FolderKey, FolderOpen, FolderPlus, FolderUp, Globe, Hand, HardDrive, Hash, History, Hourglass, House, IdCard, Image: ImageIcon, Inbox, Infinity: InfinityIcon, Info, KeyRound, KeySquare, Languages, Laptop,
      LaptopMinimal, Layers, LayoutGrid, Link, List, ListChecks, ListPlus, ListX, LoaderCircle, Lock, LockKeyhole, LockKeyholeOpen, LogIn, LogOut, Mail, Maximize2, Megaphone, MessageSquare, Mic, Minimize2, Monitor, MonitorSmartphone, MonitorUp, Moon,
      MousePointer2, Network, PanelLeftClose, PanelLeftOpen, Paperclip, Pause, Pencil, PictureInPicture2, Pin, PinOff, Play, PlugZap, Plus, Power, Radio, Receipt, RefreshCw, Repeat, Rocket, RotateCcw, Route, ScrollText, Search, Send, Server, Settings, Share2,
      Shield, ShieldCheck, ShieldOff, SlidersHorizontal, Sparkles, Square, SquareArrowOutUpRight, SquareTerminal, Sun, Sunrise, Sunset, Tag, Terminal, Timer, Trash2, TriangleAlert, Upload, UserMinus,
      UserRound, Users, Volume2, X, Zap,
    },
    attrs: { "aria-hidden": "true", "stroke-width": 1.75 },
  });
}
