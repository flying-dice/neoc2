local fs=require("@lute/fs") local h=fs.open("m.luau","r") fs.read(h) fs.close(h) error("x")
