import React from "react";
import { askNyra } from "../../services/ask-nyra";

interface AskNyraButtonProps {
  /** Builds the message sent to Cal. Called on click so it reads the entity's current details. */
  buildPrompt: () => string;
  /** `icon` is a compact square button for dense rows. */
  variant?: "full" | "icon";
  className?: string;
}

export const AskNyraButton: React.FC<AskNyraButtonProps> = ({ buildPrompt, variant = "full", className = "" }) => {
  const onClick = (event: React.MouseEvent) => {
    event.stopPropagation();
    askNyra(buildPrompt());
  };

  if (variant === "icon") {
    return (
      <button
        type="button"
        onClick={onClick}
        title="Ask Cal about this"
        aria-label="Ask Cal about this"
        className={`inline-flex items-center justify-center px-2 h-7 rounded-lg text-[11px] font-medium bg-lunar-surface hover:bg-lunar-hover text-lunar-accent border border-lunar-border transition-colors cursor-pointer ${className}`}
      >
        Ask Cal
      </button>
    );
  }

  return (
    <button
      type="button"
      onClick={onClick}
      title="Send the details of this item to Cal and get a plain-language explanation"
      className={`inline-flex items-center justify-center px-3 py-2 rounded-lg bg-lunar-surface hover:bg-lunar-hover text-xs font-medium text-lunar-accent border border-lunar-border transition-colors cursor-pointer ${className}`}
    >
      <span>Ask Cal</span>
    </button>
  );
};
