local v=require("@lute/vm").create("./nm")
print(select("#", v.count(1,nil,2,nil))) print(v.count(1,nil,2,nil)) print("x", v.make()) print("y", v.make2()) print("z", v.make3()) print("w", v.make4())
