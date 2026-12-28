local luau=require("@lute/luau")
local function dump(v,ind,seen) if type(v)~="table" then print(ind..tostring(v)) return end
 local ks={} for k in v do table.insert(ks,k) end table.sort(ks,function(a,b) return tostring(a)<tostring(b) end)
 for _,k in ks do if type(v[k])=="table" and not seen[v[k]] then seen[v[k]]=true print(ind..tostring(k)..":") dump(v[k],ind.." ",seen) else print(ind..tostring(k).."="..(type(v[k])=="table" and "T" or tostring(v[k]))) end end end
for _,s in {"local function f(): (T, U...) end","local function f<U...>(...: U...) end","type A=(a:T, ...number)->(T, ...number)","type A=()->(T,U,...number)","type A=()->(...number)","type A=()->...number","type A=()->(T)","type A=()->(T,U)","type A=()->()","type A=B<(T,...number)>","type A=B<T,...number>","type A=()->U...","type A=(T,U...)->(T,U...)","local function f(): (  T --[[x]] ,  ...number  ) end","local x:(T,...U)->()->(T,...U)"} do dump(luau.parse(s),"",{}) print("-----") end
