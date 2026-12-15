# Diagnostic: -r this to list json-related loaded features at exit.
at_exit { warn "JSONFEAT #{$LOADED_FEATURES.grep(/json.*\.so|generator|parser\.so/).inspect}" }
