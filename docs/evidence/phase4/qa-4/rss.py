import subprocess,sys,resource,time
t=time.time();p=subprocess.run(sys.argv[1:]);
print(f"RSS_MB={resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss/1024:.1f} WALL_S={time.time()-t:.2f} EXIT={p.returncode}",file=sys.stderr)
sys.exit(p.returncode)
