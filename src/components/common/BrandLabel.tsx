import React from "react";
import labelOnDark from "../../assets/cal-label-on-dark.svg";
import labelOnLight from "../../assets/cal-label-on-light.svg";

/** Pixel "CAL" wordmark. CSS shows the variant that matches the active theme. */
export const BrandLabel: React.FC<{ className?: string }> = ({ className = "" }) => (
  <>
    <img src={labelOnDark} alt="Cal" draggable={false} className={`brand-label-dark ${className}`} />
    <img src={labelOnLight} alt="Cal" draggable={false} className={`brand-label-light ${className}`} />
  </>
);