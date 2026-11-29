{
  description = "A machine inventory written in Nix";
  outputs = inputs: {
    lib.laptop = { port = 2222; enabled = true; };
  };
}
