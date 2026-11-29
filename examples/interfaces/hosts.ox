interface HasPort {
  port: Int;
}

interface PortRange extends HasPort {
  portAt(self, offset: Int): Int = self.port + offset;
}

interface Named {
  name: String;
}

interface Service extends Named, PortRange {}

let
  ssh = Service {
    name = "ssh";
    port = 22;
  };
  web = Service {
    name = "web";
    port = 80;
    portAt(self, offset) = self.port + offset + 1000;
  };
  describe = (s: Named & PortRange) => {
    name = s.name;
    nextPort = s:portAt(1);
  };
  fromWeb = web::portAt;
in {
  service = describe(ssh);
  bound = web:portAt(1);
  rebound = fromWeb(ssh, 1);
}
