#!/usr/bin/env python3
"""Compares two read-row tables (name, flag, start, end, row): cmprows.py RGV.tsv IGV.tsv"""
import sys
def load(p):
    d={}
    for i,l in enumerate(open(p)):
        if i==0: continue
        n,f,s,e,r=l.rstrip('\n').split('\t'); d[(n,f,s,e)]=int(r)
    return d
a,b=load(sys.argv[1]),load(sys.argv[2])
only_a=set(a)-set(b); only_b=set(b)-set(a)
both=set(a)&set(b); diff=[k for k in both if a[k]!=b[k]]
print(f"reads: first {len(a)}, second {len(b)}; only in first {len(only_a)}, only in second {len(only_b)}; in both {len(both)}, on a different row {len(diff)}; rows {max(a.values(),default=-1)+1} vs {max(b.values(),default=-1)+1}")
for k in sorted(only_a)[:3]: print(" only first:",k)
for k in sorted(only_b)[:3]: print(" only second:",k)
for k in sorted(diff,key=lambda k:int(k[2]))[:5]: print(" differs:",k,a[k],b[k])
