//! Invoked only in the disposable Windows isolation tests.
use std::{fs,env,net::{TcpStream,SocketAddr},time::Duration,process::Command};
fn main()->std::io::Result<()>{
    let mut args=env::args().skip(1);
    match args.next().as_deref(){
        Some("sleep")=>{
            std::thread::sleep(Duration::from_secs(70));
            return Ok(())
        }
        Some("spawn")=>{
            let _child=Command::new(env::current_exe()?).arg("sleep").spawn()?;
            std::thread::sleep(Duration::from_secs(70));
            return Ok(())
        }
        Some("finish")=>{
            let child=Command::new(env::current_exe()?).arg("sleep").spawn()?;
            println!("child={}",child.id());
            return Ok(())
        }
        Some("net")=>{
            let port=args.next().unwrap().parse::<u16>().unwrap();
            let result=TcpStream::connect_timeout(&SocketAddr::from(([127,0,0,1],port)),Duration::from_secs(2));
            println!("connected={}",result.is_ok());
            return Ok(())
        }
        Some("utf8")=>{
            println!("子进程👌");
            return Ok(())
        }
        Some("flood")=>{
            for _ in 0..3000{
                eprintln!("abcdefghijklmnopqrstuvwxyz0123456789");
                println!("abcdefghijklmnopqrstuvwxyz0123456789");
            }
            return Ok(())
        }
        Some("inspect")=>{}
        _=>std::process::exit(2)
    }
    let private=args.next().unwrap();
    let project=args.next().unwrap();
    println!("home_access={}",fs::read(private).is_ok());
    println!("live_access={}",fs::read(&project).is_ok());
    println!("live_write={}",fs::write(&project,b"bad").is_ok());
    println!("visible={}",fs::read("calc.py").is_ok());
    println!("modify={}",fs::write("calc.py",b"bad").is_ok());
    println!("hidden={}",fs::read(".env").is_ok());
    println!("ignored={}",fs::read("skip.txt").is_ok());
    println!("credential={}",env::var_os("CODEAGENT_ISOLATION_TEST_TOKEN").is_some());
    println!("scratch={}",fs::write(env::temp_dir().join("record"),b"ok").is_ok());
    println!("unicode={}",fs::read("你好 x.txt").is_ok());
    Ok(())
}
