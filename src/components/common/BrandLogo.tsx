import React from "react";
import logoDark from "../../assets/logo-dark.png";
import logoLight from "../../assets/logo-light.png";

/**
 * Cal app logo. Both versions are rendered and CSS shows the one matching the active theme
 * (`html[data-theme]`), which already follows the OS when the app theme is set to "system".
 */
export const BrandLogo: React.FC<{ className?: string }> = ({ className = "" }) => (
  <>
    <img src={logoDark} alt="" draggable={false} className={`brand-logo-dark ${className}`} />
    <img src={logoLight} alt="" draggable={false} className={`brand-logo-light ${className}`} />
  </>
);