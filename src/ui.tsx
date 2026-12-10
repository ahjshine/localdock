// Small shadcn-style primitives, written in place (no generator, no Radix) to keep the bundle tiny.
import { Check, Copy } from "lucide-react";
import { useState, type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode } from "react";
import { STATUS_LABEL, busy, type Status } from "./api";

export const cx = (...c: (string | false | null | undefined)[]) => c.filter(Boolean).join(" ");

export function Switch({ checked, onChange, disabled, label, pending }: {
  checked: boolean; onChange: (v: boolean) => void; disabled?: boolean; label: string; pending?: boolean;
}) {
  return (
    <button
      role="switch"
      aria-checked={checked}
      aria-label={label}
      aria-busy={pending}
      disabled={disabled}
      onClick={(e) => { e.stopPropagation(); onChange(!checked); }}
      className={cx(
        "relative inline-flex h-[22px] w-[38px] shrink-0 items-center rounded-full border transition-colors duration-150",
        checked ? "border-transparent bg-[var(--switch-on)]" : "border-input bg-muted",
        disabled && "opacity-50",
      )}
    >
      <span
        className={cx(
          "grid h-[16px] w-[16px] place-items-center rounded-full bg-white shadow-sm transition-transform duration-150",
          checked ? "translate-x-[18px]" : "translate-x-[2px]",
        )}
      >
        {pending && <span className="spin block h-2.5 w-2.5 rounded-full border-[1.5px] border-zinc-300 border-t-zinc-600" />}
      </span>
    </button>
  );
}

type BtnProps = ButtonHTMLAttributes<HTMLButtonElement> & { variant?: "default" | "primary" | "ghost" | "danger"; size?: "sm" | "md" };
export function Button({ variant = "default", size = "md", className, ...p }: BtnProps) {
  return (
    <button
      {...p}
      className={cx(
        "inline-flex items-center justify-center gap-1.5 rounded-md font-medium transition-colors disabled:opacity-50 disabled:pointer-events-none",
        size === "sm" ? "h-7 px-2.5 text-[12px]" : "h-8 px-3 text-[13px]",
        variant === "primary" && "bg-primary text-primary-foreground hover:opacity-90",
        variant === "default" && "border border-border bg-background hover:bg-accent",
        variant === "ghost" && "hover:bg-accent",
        variant === "danger" && "border border-border bg-background text-bad hover:bg-accent",
        className,
      )}
    />
  );
}

export function IconButton({ label, children, className, ...p }: ButtonHTMLAttributes<HTMLButtonElement> & { label: string }) {
  return (
    <button
      {...p}
      aria-label={label}
      title={label}
      className={cx("grid h-7 w-7 shrink-0 place-items-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:opacity-40", className)}
    >
      {children}
    </button>
  );
}

export function CopyButton({ text, label }: { text: string; label: string }) {
  const [done, setDone] = useState(false);
  return (
    <IconButton
      label={done ? "Copied" : label}
      onClick={async (e) => {
        e.stopPropagation();
        await navigator.clipboard.writeText(text);
        setDone(true);
        setTimeout(() => setDone(false), 1200);
      }}
    >
      {done ? <Check size={14} className="text-ok" /> : <Copy size={14} />}
    </IconButton>
  );
}

const DOT: Record<Status, string> = {
  stopped: "bg-zinc-400 dark:bg-zinc-500",
  starting: "bg-warn pulse",
  restarting: "bg-warn pulse",
  stopping: "bg-warn pulse",
  running: "bg-ok",
  error: "bg-bad",
  portConflict: "bg-conflict",
  configRequired: "bg-warn",
  external: "bg-info",
};
const TEXT: Partial<Record<Status, string>> = {
  running: "text-ok", error: "text-bad", portConflict: "text-conflict", configRequired: "text-warn", external: "text-info",
  starting: "text-warn", restarting: "text-warn", stopping: "text-warn",
};

/** Status is always dot + text label: never colour alone. */
export function StatusLabel({ status, className }: { status: Status; className?: string }) {
  return (
    <span className={cx("inline-flex items-center gap-1.5", TEXT[status] ?? "text-muted-foreground", className)}>
      <span aria-hidden className={cx("h-[7px] w-[7px] rounded-full", DOT[status])} />
      {STATUS_LABEL[status]}{busy(status) && "…"}
    </span>
  );
}

const LANG: Record<string, string> = {
  "Node.js": "bg-green-600/12 text-green-700 dark:text-green-400",
  Python: "bg-blue-600/12 text-blue-700 dark:text-blue-400",
  Go: "bg-cyan-600/12 text-cyan-700 dark:text-cyan-400",
  Rust: "bg-orange-600/12 text-orange-700 dark:text-orange-400",
  Java: "bg-red-600/12 text-red-700 dark:text-red-400",
  "C#": "bg-violet-600/12 text-violet-700 dark:text-violet-400",
  PHP: "bg-indigo-600/12 text-indigo-700 dark:text-indigo-400",
  Docker: "bg-sky-600/12 text-sky-700 dark:text-sky-400",
};
const MONO: Record<string, string> = {
  Express: "Ex", Fastify: "Fy", NestJS: "Ns", Koa: "Ko", hapi: "Hp", Hono: "Ho", Apollo: "Ap", FastAPI: "Fa", Flask: "Fl",
  Django: "Dj", "Spring Boot": "Sb", "ASP.NET Core": "C#", Laravel: "La", "Docker Compose": "Dc", Go: "Go",
  "Actix Web": "Ax", Axum: "Az", Rocket: "Rk",
};
export function FrameworkIcon({ language, framework, size = 28 }: { language: string; framework: string; size?: number }) {
  const mono = MONO[framework] ?? (framework || language || "?").slice(0, 2);
  return (
    <span
      aria-hidden
      style={{ width: size, height: size }}
      className={cx("grid shrink-0 place-items-center rounded-[7px] text-[11px] font-semibold tracking-tight", LANG[language] ?? "bg-muted text-muted-foreground")}
    >
      {mono}
    </span>
  );
}

export function Input(p: InputHTMLAttributes<HTMLInputElement>) {
  return (
    <input
      {...p}
      className={cx(
        "h-8 w-full rounded-md border border-input bg-background px-2.5 text-[13px] outline-none placeholder:text-muted-foreground/70 focus:border-ring focus:ring-2 focus:ring-ring/25",
        p.className,
      )}
    />
  );
}

export function Field({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <label className="grid gap-1">
      <span className="text-[12px] font-medium">{label}</span>
      {children}
      {hint && <span className="text-[11.5px] text-muted-foreground">{hint}</span>}
    </label>
  );
}

export function Checkbox({ checked, onChange, label, hint }: { checked: boolean; onChange: (v: boolean) => void; label: string; hint?: string }) {
  return (
    <label className="flex items-start gap-2.5 py-1">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} className="mt-0.5 h-4 w-4 accent-[var(--switch-on)]" />
      <span className="grid">
        <span>{label}</span>
        {hint && <span className="text-[11.5px] text-muted-foreground">{hint}</span>}
      </span>
    </label>
  );
}
